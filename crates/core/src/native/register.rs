//! How builtins are registered: as data the embedder hands to `Vm::new` (a `Realm`), from which
//! the VM makes the objects (`realm.rs`). The builtins crate (`tsundere-builtins`) defines its realm
//! with these types; the VM knows nothing else about it.

use super::NativeFn;
use crate::error::Kind as ErrorKind;

/// One function of a builtin object's table: its name, the function, its `length` (the number of
/// parameters the spec lists before the optional ones).
pub type Method = (&'static str, NativeFn, u8);

/// A builtin object as data: its functions and its number- and string-valued properties
/// (`Math.PI`, `Error.prototype.name`). Adding a builtin is adding one function and one line.
///
/// A name `@@iterator` (`@@hasInstance`, ...) is the property under that well-known symbol
/// (`realm::table_key`); a function there is named `[Symbol.iterator]`, as in JS. The ones
/// that change an operation (`@@hasInstance`, `@@toPrimitive`) and `@@toStringTag` are read-only,
/// as JS has them.
pub struct Table {
    pub methods: &'static [Method],
    pub numbers: &'static [(&'static str, f64)],
    pub strings: &'static [(&'static str, &'static str)],
    /// Properties whose value is a well-known symbol (`Symbol.iterator`): the name and the symbol.
    pub symbols: &'static [(&'static str, WellKnown)],
    /// Properties whose value is the function of another entry of `methods`, the same object:
    /// the name and the method's (`("@@iterator", "values")` on `Array.prototype`).
    pub aliases: &'static [(&'static str, &'static str)],
    /// Accessor properties with a getter and no setter (`Map.prototype.size`): the name and the
    /// getter, a function named `get <name>` with a `length` of 0. Reading the property calls it
    /// with the receiver as `this`; assigning to it is a TypeError in strict code, as in JS.
    pub getters: &'static [(&'static str, NativeFn)],
    /// Accessor properties with both halves (`Iterator.prototype.constructor`): the name, the
    /// getter (named `get <name>`, `length` 0) and the setter (named `set <name>`, `length` 1).
    pub accessors: &'static [(&'static str, NativeFn, NativeFn)],
}

/// A well-known symbol. A table names a property under one as `@@iterator` (`realm::table_key`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WellKnown {
    Iterator,
    AsyncIterator,
    HasInstance,
    ToPrimitive,
    ToStringTag,
    /// The methods a string method hands its argument to (`"s".match(re)` calls
    /// `re[Symbol.match]`): `RegExp.prototype`'s.
    Match,
    MatchAll,
    Replace,
    Search,
    Split,
    /// The constructor's getter a subclass may override (`get [Symbol.species]`); the builtins
    /// here do not consult it (they make their own kind).
    Species,
    IsConcatSpreadable,
    Unscopables,
}

impl WellKnown {
    pub(crate) fn key(self) -> u32 {
        match self {
            WellKnown::Iterator => crate::rt::SYM_ITERATOR,
            WellKnown::AsyncIterator => crate::rt::SYM_ASYNC_ITERATOR,
            WellKnown::HasInstance => crate::rt::SYM_HAS_INSTANCE,
            WellKnown::ToPrimitive => crate::rt::SYM_TO_PRIMITIVE,
            WellKnown::ToStringTag => crate::rt::SYM_TO_STRING_TAG,
            WellKnown::Match => crate::rt::SYM_MATCH,
            WellKnown::MatchAll => crate::rt::SYM_MATCH_ALL,
            WellKnown::Replace => crate::rt::SYM_REPLACE,
            WellKnown::Search => crate::rt::SYM_SEARCH,
            WellKnown::Split => crate::rt::SYM_SPLIT,
            WellKnown::Species => crate::rt::SYM_SPECIES,
            WellKnown::IsConcatSpreadable => crate::rt::SYM_IS_CONCAT_SPREADABLE,
            WellKnown::Unscopables => crate::rt::SYM_UNSCOPABLES,
        }
    }
}

impl Table {
    /// A table with nothing in it, to start a `const` from (`..Table::EMPTY`).
    pub const EMPTY: Table = Table { methods: &[], numbers: &[], strings: &[], symbols: &[], aliases: &[], getters: &[], accessors: &[] };
}

/// A prototype the VM itself needs to find: what a new array inherits from, where a property of a
/// string, a number or a boolean is looked up, what each kind of error the VM raises inherits
/// from, what plain objects and functions inherit from. A realm provides every one of them
/// (`Vm::new` checks).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Intrinsic {
    ArrayPrototype,
    StringPrototype,
    NumberPrototype,
    BooleanPrototype,
    ErrorPrototype(ErrorKind),
    /// What every plain object inherits from: the prototype of the class that names it as its
    /// `intrinsic` (`Object`). Optional: without it a plain object inherits nothing. Made first,
    /// so that every other prototype inherits from it.
    ObjectPrototype,
    /// What every function inherits from (`call`, `apply`, `bind`), a `prototypes` entry.
    /// Optional: without it a function inherits nothing. Made right after `ObjectPrototype`, so
    /// that every builtin's methods inherit from it too.
    FunctionPrototype,
    /// Where a property read on a symbol looks (`description` aside). Optional: without it a
    /// symbol has no methods.
    SymbolPrototype,
    /// %IteratorPrototype%, what the iterators of the builtins inherit from (`[Symbol.iterator]()
    /// { return this; }`). Optional, a `prototypes` entry, like the two below.
    IteratorPrototype,
    /// %ArrayIteratorPrototype% and %StringIteratorPrototype%: the prototypes of the iterator
    /// objects `values()` and `[Symbol.iterator]()` return (`Cx::new_object_from`). They inherit
    /// from `IteratorPrototype` (`parent`), which comes before them in `prototypes`.
    ArrayIteratorPrototype,
    StringIteratorPrototype,
    /// What a generator function's `prototype` inherits from (`next`, `return`, `throw`), a
    /// `prototypes` entry. Optional: without it a generator has no methods.
    GeneratorPrototype,
    /// %MapIteratorPrototype% and %SetIteratorPrototype%: the prototypes of the iterators a `Map`
    /// and a `Set` make (`Cx::new_object_with`), inheriting from `IteratorPrototype`, as the
    /// array iterator's does. Optional.
    MapIteratorPrototype,
    SetIteratorPrototype,
    /// %RegExpStringIteratorPrototype%: the prototype of the iterator `matchAll` returns,
    /// inheriting from `IteratorPrototype`. Optional.
    RegExpStringIteratorPrototype,
    /// %TypedArray%.prototype: what the prototypes of the typed arrays' classes inherit from
    /// (their `extends`), a `prototypes` entry. Optional.
    TypedArrayPrototype,
    /// %GeneratorFunction.prototype%, %AsyncFunction.prototype% and
    /// %AsyncGeneratorFunction.prototype%: what generator functions, async functions and async
    /// generator functions inherit from instead of `Function.prototype` (`prototypes` entries,
    /// inheriting from it). The realm links the generator ones with the prototypes of their
    /// objects: `GeneratorFunctionPrototype.prototype` is `GeneratorPrototype`, whose
    /// `constructor` points back, and the same for the async pair. Optional.
    GeneratorFunctionPrototype,
    AsyncFunctionPrototype,
    AsyncGeneratorFunctionPrototype,
    /// %AsyncIteratorPrototype% (`[Symbol.asyncIterator]() { return this; }`), what the two
    /// below inherit from. Optional, `prototypes` entries.
    AsyncIteratorPrototype,
    /// What an async generator function's `prototype` inherits from (`next`, `return`, `throw`).
    AsyncGeneratorPrototype,
    /// The prototype of the iterator `for await` and `yield*` wrap a sync iterator in
    /// (CreateAsyncFromSyncIterator, the realm's `async_from_sync`).
    AsyncFromSyncIteratorPrototype,
    /// %IteratorHelperPrototype% (what `map`, `filter`, `take`, `drop` and `flatMap` return) and
    /// %WrapForValidIteratorPrototype% (what `Iterator.from` wraps an iterator that does not
    /// inherit from `Iterator.prototype` in), inheriting from `IteratorPrototype`. Optional.
    IteratorHelperPrototype,
    WrapForValidIteratorPrototype,
    /// `ArrayBuffer.prototype`: what the buffer of a typed array whose bytes are its own is made an
    /// instance of when the program first asks for it (`typedarray::buffer_of`), the prototype of
    /// the class that names it as its `intrinsic` (`ArrayBuffer`). Optional.
    ArrayBufferPrototype,
    /// `BigInt.prototype`: where a property read on a BigInt looks, the prototype of the class
    /// that names it as its `intrinsic` (`BigInt`). Optional: without it a BigInt has no methods.
    BigIntPrototype,
}

impl Intrinsic {
    /// Every intrinsic a realm must provide (`ObjectPrototype` and `FunctionPrototype` are
    /// optional).
    pub const ALL: [Intrinsic; 9] = [
        Intrinsic::ArrayPrototype,
        Intrinsic::StringPrototype,
        Intrinsic::NumberPrototype,
        Intrinsic::BooleanPrototype,
        Intrinsic::ErrorPrototype(ErrorKind::Error),
        Intrinsic::ErrorPrototype(ErrorKind::Type),
        Intrinsic::ErrorPrototype(ErrorKind::Range),
        Intrinsic::ErrorPrototype(ErrorKind::Reference),
        Intrinsic::ErrorPrototype(ErrorKind::Syntax),
    ];

    /// What a `prototypes` entry of this intrinsic inherits from, by the language's definition:
    /// `Object.prototype` (`None`) but for the iterator prototypes and the functions' ones.
    pub fn parent(self) -> Option<Intrinsic> {
        match self {
            Intrinsic::ArrayIteratorPrototype
            | Intrinsic::StringIteratorPrototype
            | Intrinsic::GeneratorPrototype
            | Intrinsic::MapIteratorPrototype
            | Intrinsic::SetIteratorPrototype
            | Intrinsic::RegExpStringIteratorPrototype
            | Intrinsic::IteratorHelperPrototype
            | Intrinsic::WrapForValidIteratorPrototype => Some(Intrinsic::IteratorPrototype),
            Intrinsic::GeneratorFunctionPrototype | Intrinsic::AsyncFunctionPrototype | Intrinsic::AsyncGeneratorFunctionPrototype => {
                Some(Intrinsic::FunctionPrototype)
            }
            Intrinsic::AsyncGeneratorPrototype | Intrinsic::AsyncFromSyncIteratorPrototype => Some(Intrinsic::AsyncIteratorPrototype),
            _ => None,
        }
    }
}

/// A constructor and its prototype, as data: a native function (called with or without `new`)
/// whose `prototype` is an object the VM makes from `prototype`, inheriting from the `extends`
/// intrinsic (or from nothing), and whose own functions are `statics`. The constructor makes its
/// instances with `Cx::new_instance(&CLASS)`, which gives them that prototype. The error
/// constructors, `Array`, `Object`, `Map` and `Date` are registered this way.
///
/// A class is identified by its address, so it is a `static`, never a `const`.
pub struct Class {
    pub name: &'static str,
    pub constructor: NativeFn,
    /// The constructor's `length`.
    pub length: u8,
    pub prototype: &'static Table,
    /// The constructor's own properties (`String.fromCharCode`, `Number.MAX_SAFE_INTEGER`): the
    /// VM defines them on each constructor it makes, not enumerable, as JS has them.
    pub statics: &'static Table,
    /// What the prototype inherits from: an intrinsic made before this class (an earlier
    /// `prototypes` entry or class), or nothing.
    pub extends: Option<Intrinsic>,
    /// The intrinsic this class's prototype is, when the VM needs it (`Error.prototype`). One that
    /// is made before the classes (a root, a `prototypes` entry: `Iterator`'s is
    /// %IteratorPrototype%, which the builtin iterators' prototypes inherit from) is taken as it
    /// is, and `prototype` is then the table it was made from.
    pub intrinsic: Option<Intrinsic>,
}

/// A global binding: its name and what the VM makes for it.
pub enum Global {
    /// A function and its `length`.
    Function(&'static str, NativeFn, u8),
    /// An object made from a table (`Math`).
    Object(&'static str, &'static Table),
    /// A constructor with its prototype.
    Class(&'static Class),
    /// A class whose constructor no program names (%TypedArray%, which the typed arrays'
    /// constructors inherit from): made as a `Class` is, under a binding name no identifier
    /// spells ("%TypedArray%"), and with no property of the global object.
    Hidden(&'static str, &'static Class),
    /// A number (`NaN`, `Infinity`). The compiler refuses an assignment to those two, which JS
    /// makes read-only.
    Number(&'static str, f64),
    /// The global object (`globalThis`): one object per VM, with the other globals as its
    /// properties (not enumerable), which every module shares. A property a program adds to it
    /// is a property and no more: a name is resolved to a global at compile time, so
    /// `globalThis.x = 1` does not make a bare `x`. It has no `globalThis` of its own (that
    /// would be a cycle).
    This(&'static str),
}

impl Global {
    pub fn name(&self) -> &'static str {
        match self {
            Global::Function(name, ..) | Global::Object(name, _) | Global::Number(name, _) | Global::This(name) | Global::Hidden(name, _) => {
                name
            }
            Global::Class(c) => c.name,
        }
    }

    /// The class of a `Class` or a `Hidden` binding.
    pub fn class(&self) -> Option<&'static Class> {
        match self {
            Global::Class(c) | Global::Hidden(_, c) => Some(c),
            _ => None,
        }
    }
}

/// Everything a program starts with, which the embedder passes to `Vm::new`: the global bindings,
/// in the order of the first module slots (the compiler resolves their names from
/// `global_names`), and the prototypes no global constructor makes yet (`String.prototype`),
/// made first, in order.
pub struct Realm {
    pub globals: &'static [Global],
    pub prototypes: &'static [(Intrinsic, &'static Table)],
    /// What starts an async function's call: given the call's frame as a generator object (its
    /// one argument), it returns the promise the call evaluates to and drives the generator,
    /// each `await` a step (`AsyncStart`, `interp/generator.rs`). `None`: a realm without
    /// promises, where calling an async function throws a TypeError that says so.
    pub async_start: Option<NativeFn>,
    /// What starts an async generator function's call: given the call's frame as a generator
    /// object and the prototype of the object to make (the function's `prototype`, or
    /// `AsyncGeneratorPrototype`), it returns the async generator object, which drives the
    /// frame (`AsyncStart`, `interp/generator.rs`). `None`: calling one throws a TypeError.
    pub async_generator_start: Option<NativeFn>,
    /// CreateAsyncFromSyncIterator: given a sync iterator and its `next`, the async iterator
    /// that `for await` and an async generator's `yield*` step instead (`interp/iter_async.rs`).
    /// `None`: doing either over a sync iterable throws a TypeError.
    pub async_from_sync: Option<NativeFn>,
    /// The functions of the global `Math` as functions of doubles, by their names: what a call
    /// of one with numbers computes with no call made (`MathF`, `interp/math.rs`). Each is the
    /// builtin's own arithmetic: the same bits. Empty: every such call is made.
    pub math: &'static [(&'static str, MathKernel)],
}

/// A `Math` function of one or of two numbers (`Realm::math`).
#[derive(Clone, Copy)]
pub enum MathKernel {
    One(fn(f64) -> f64),
    Two(fn(f64, f64) -> f64),
}

impl Realm {
    /// The names of the global bindings, in slot order: what the compiler is given.
    pub fn global_names(&self) -> Vec<&'static str> {
        self.globals.iter().map(Global::name).collect()
    }
}
