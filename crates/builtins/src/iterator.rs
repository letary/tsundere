//! The iterators the builtins make: %IteratorPrototype% (`[Symbol.iterator]() { return this; }`,
//! what every one of them inherits from, which is `Iterator.prototype` and carries the helpers
//! of `iterator_helpers.rs`), the array iterator (`values()`, which is also
//! `[Symbol.iterator]()`, `keys()` and `entries()` of an array or any array-like) and the string
//! iterator (`String.prototype[Symbol.iterator]()`, by code point); the global `Iterator` and
//! `Iterator.from`, with the wrapper it puts around an iterator that does not inherit from
//! `Iterator.prototype` (%WrapForValidIteratorPrototype%, its record as native data).
//!
//! An iterator is a plain object whose prototype is %ArrayIteratorPrototype% or
//! %StringIteratorPrototype% (`next` and `[Symbol.toStringTag]` live there). Its state is in
//! hidden properties under names no program can spell (`Name::internal`: no key a program has,
//! no listing of keys, no copy shows them), read back with `Cx::own_data`, so an object that
//! merely inherits from an iterator is no iterator to `next`:
//!
//! ```text
//! array iterator    ITERATED  the array-like, undefined once done   INDEX  the next index
//!                   KIND      what `next` yields (`Kind`)
//! string iterator   STRING    the string, undefined once done       INDEX  the next unit
//! ```
//!
//! `for..of`, spread and patterns over an array or a string make none of these while the
//! value's `[Symbol.iterator]` is the one made here: the VM walks the elements itself
//! (`interp/iter.rs`). Calling the method (`arr.entries()`, `arr[Symbol.iterator]()`) makes the
//! object, and iterating that is the protocol: a `next` call and a result object per step.

use crate::array::code_point_units;
use crate::collection::incompatible as incompatible_receiver;
use crate::iterator_helpers::{self as helpers, Record, inherits_iterator};
use crate::message_text;
use crate::string::this_string;
use tsundere_core::native::{Args, Class, Cx, Handle, Intrinsic, Name, Table, Throw, Trace, WellKnown};

/// `Iterator`: an abstract class (`new Iterator()` throws, a subclass constructs), whose
/// prototype is %IteratorPrototype% itself, made as a `prototypes` entry before the builtin
/// iterators' prototypes that inherit from it (`Class::intrinsic`).
pub static ITERATOR: Class = Class {
    name: "Iterator",
    constructor: iterator,
    length: 0,
    prototype: &ITERATOR_PROTOTYPE,
    statics: &STATICS,
    extends: None,
    intrinsic: Some(Intrinsic::IteratorPrototype),
};

/// %IteratorPrototype%: `[Symbol.iterator]() { return this; }`, the helpers
/// (`iterator_helpers.rs`), and `constructor` and `[Symbol.toStringTag]` as the accessors the
/// spec makes them (a setter that defines the property on its receiver, so that assigning
/// either on an object that inherits from it works as if they were writable data properties).
pub const ITERATOR_PROTOTYPE: Table = Table {
    methods: &[
        ("drop", helpers::drop, 1),
        ("every", helpers::every, 1),
        ("filter", helpers::filter, 1),
        ("find", helpers::find, 1),
        ("flatMap", helpers::flat_map, 1),
        ("forEach", helpers::for_each, 1),
        ("map", helpers::map, 1),
        ("reduce", helpers::reduce, 1),
        ("some", helpers::some, 1),
        ("take", helpers::take, 1),
        ("toArray", helpers::to_array, 0),
        ("@@iterator", iterator_self, 0),
    ],
    accessors: &[("constructor", get_constructor, set_constructor), ("@@toStringTag", get_tag, set_tag)],
    ..Table::EMPTY
};

const STATICS: Table = Table { methods: &[("from", from, 1)], ..Table::EMPTY };

/// %WrapForValidIteratorPrototype%: what `Iterator.from` wraps an iterator in that does not
/// inherit from `Iterator.prototype` (native data: its record).
pub const WRAP_PROTOTYPE: Table = Table { methods: &[("next", wrap_next, 0), ("return", wrap_return, 0)], ..Table::EMPTY };

pub const ARRAY_ITERATOR_PROTOTYPE: Table =
    Table { methods: &[("next", array_next, 0)], strings: &[("@@toStringTag", "Array Iterator")], ..Table::EMPTY };

pub const STRING_ITERATOR_PROTOTYPE: Table =
    Table { methods: &[("next", string_next, 0)], strings: &[("@@toStringTag", "String Iterator")], ..Table::EMPTY };

const ITERATED: Name = Name::internal(0);
const INDEX: Name = Name::internal(1);
const KIND: Name = Name::internal(2);
const STRING: Name = Name::internal(3);

/// What an array iterator's `next` yields.
#[derive(Clone, Copy)]
pub(crate) enum Kind {
    Keys = 0,
    Values = 1,
    Entries = 2,
}

/// `%IteratorPrototype%[Symbol.iterator]()`: `this`, so that an iterator is iterable.
pub fn iterator_self(_cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    Ok(this.clone())
}

/// `Iterator()`: a TypeError called, and constructed as itself; a subclass's instance otherwise.
pub fn iterator(cx: &mut Cx, _this: &Handle, _args: Args) -> Result<Handle, Throw> {
    if !cx.is_construct() {
        return Err(cx.type_error("Constructor Iterator requires 'new'"));
    }
    let nt = cx.new_target();
    if cx.is_native(&nt, iterator) {
        return Err(cx.type_error("Abstract class Iterator not directly constructable"));
    }
    Ok(cx.new_instance(&ITERATOR))
}

/// `get Iterator.prototype.constructor`: %Iterator%.
fn get_constructor(cx: &mut Cx, _this: &Handle, _args: Args) -> Result<Handle, Throw> {
    Ok(cx.class_constructor(&ITERATOR))
}

fn set_constructor(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let key = cx.string("constructor")?;
    set_ignoring_prototype(cx, this, &key, args.get(0), "constructor")
}

/// `get Iterator.prototype[Symbol.toStringTag]`: "Iterator".
fn get_tag(cx: &mut Cx, _this: &Handle, _args: Args) -> Result<Handle, Throw> {
    cx.string("Iterator")
}

fn set_tag(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    set_ignoring_prototype(cx, this, &Handle::well_known(WellKnown::ToStringTag), args.get(0), "[Symbol.toStringTag]")
}

/// SetterThatIgnoresPrototypeProperties(this, %Iterator.prototype%, key, v): the setters of the
/// two accessors. On `Iterator.prototype` itself a TypeError (as a read-only property would
/// give); on another object an own property is assigned, or defined when it has none.
fn set_ignoring_prototype(cx: &mut Cx, this: &Handle, key: &Handle, v: &Handle, what: &str) -> Result<Handle, Throw> {
    if !this.is_object() {
        return Err(cx.type_error(&format!("set Iterator.prototype{} called on non-object", dotted(what))));
    }
    if this.strict_equals(&cx.class_prototype(&ITERATOR)) {
        let name = if key.is_symbol() { "Symbol(Symbol.toStringTag)" } else { what };
        return Err(cx.type_error(&format!("Cannot assign to read only property '{name}' of object '[object Object]'")));
    }
    match cx.own_property(this, key)? {
        None => cx.create_data_property(this, key, v)?,
        Some(_) => cx.set_key(this, key, v)?,
    }
    Ok(Handle::undefined())
}

/// `.name`, or `[Symbol.x]` as it is.
fn dotted(what: &str) -> String {
    if what.starts_with('[') { what.to_string() } else { format!(".{what}") }
}

/// GetIteratorFlattenable(o): an object's iterator (its `[Symbol.iterator]()`, or the object
/// itself when it has none) as a record, its `next` read once. A primitive is a TypeError
/// unless `strings` lets a string through (`Iterator.from`; `flatMap` does not flatten strings).
pub(crate) fn flattenable(cx: &mut Cx, o: &Handle, strings: bool, method: &str) -> Result<Record, Throw> {
    if !o.is_object() && !(strings && o.is_string()) {
        return Err(cx.type_error(&format!("{method} called on non-object")));
    }
    let m = cx.get_key(o, &Handle::well_known(WellKnown::Iterator))?;
    let iterator = if m.is_nullish() {
        o.clone()
    } else {
        if !m.is_callable() {
            let what = cx.describe(&m);
            return Err(cx.type_error(&format!("{what} is not a function")));
        }
        cx.call(&m, o, &[])?
    };
    if !iterator.is_object() {
        return Err(cx.type_error(&format!("{method} called on non-object")));
    }
    let next = cx.get(&iterator, "next")?;
    Ok(Record { iterator, next })
}

impl Trace for Record {
    fn trace(&self, visit: &mut dyn FnMut(&Handle)) {
        visit(&self.iterator);
        visit(&self.next);
    }
}

/// `Iterator.from(o)`: the iterator of `o` (an iterable, an iterator, a string) as it is when it
/// inherits from `Iterator.prototype`, else wrapped in an object that does
/// (%WrapForValidIteratorPrototype%: `next` and `return` forwarded to it).
pub fn from(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let record = flattenable(cx, args.get(0), true, "Iterator.from")?;
    if inherits_iterator(cx, &record.iterator) {
        return Ok(record.iterator);
    }
    Ok(cx.new_object_with(Intrinsic::WrapForValidIteratorPrototype, record))
}

/// The record a wrapper holds (copies of its handles), or the TypeError of `method`.
fn wrapped(cx: &mut Cx, this: &Handle, method: &str) -> Result<(Handle, Handle), Throw> {
    match cx.with_data(this, |r: &mut Record| (r.iterator.clone(), r.next.clone())) {
        Some(r) => Ok(r),
        None => Err(incompatible_receiver(cx, method, this)),
    }
}

/// `%WrapForValidIteratorPrototype%.next()`: the wrapped iterator's `next()`, as it answers.
pub fn wrap_next(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let (it, next) = wrapped(cx, this, "%WrapForValidIteratorPrototype%.next")?;
    cx.call(&next, &it, &[])
}

/// `%WrapForValidIteratorPrototype%.return()`: the wrapped iterator's `return()`, or a done
/// result when it has none.
pub fn wrap_return(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let (it, _) = wrapped(cx, this, "%WrapForValidIteratorPrototype%.return")?;
    let m = cx.get(&it, "return")?;
    if m.is_nullish() {
        return Ok(cx.iter_result(Handle::undefined(), true));
    }
    if !m.is_callable() {
        let what = cx.describe(&m);
        return Err(cx.type_error(&format!("{what} is not a function")));
    }
    cx.call(&m, &it, &[])
}

/// CreateArrayIterator(o, kind): a new iterator over the array-like `o` (an array, a string as
/// its wrapper would be read, any object with a `length`).
pub(crate) fn array_iterator(cx: &mut Cx, o: &Handle, kind: Kind) -> Handle {
    let it = cx.new_object_from(Intrinsic::ArrayIteratorPrototype);
    cx.define_hidden(&it, ITERATED, o);
    cx.define_hidden(&it, INDEX, &Handle::int(0));
    cx.define_hidden(&it, KIND, &Handle::int(kind as i32));
    it
}

/// The TypeError of a `next` called on something that is not its iterator (V8's message).
fn incompatible(cx: &mut Cx, what: &str, this: &Handle) -> Throw {
    match message_text(cx, this) {
        Ok(text) => cx.type_error(&format!("Method {what}.prototype.next called on incompatible receiver {text}")),
        Err(t) => t,
    }
}

/// The index an iterator keeps (`INDEX`: an integer `next` wrote).
fn index_of(cx: &mut Cx, it: &Handle) -> u64 {
    cx.own_data(it, INDEX).and_then(|i| i.as_f64()).unwrap_or(0.0) as u64
}

/// `%ArrayIteratorPrototype%.next()`: the next index, element or `[index, element]` of the
/// array-like, whose length is read again at each step (an array that grows meanwhile yields the
/// new elements); once past the end the iterator lets go of it and stays done.
pub fn array_next(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let Some(kind) = cx.own_data(this, KIND) else { return Err(incompatible(cx, "Array Iterator", this)) };
    let a = cx.own_data(this, ITERATED).unwrap_or_else(Handle::undefined);
    if a.is_undefined() {
        return Ok(cx.iter_result(Handle::undefined(), true));
    }
    let index = index_of(cx, this);
    if index >= cx.length_of_array_like(&a)? {
        cx.define_hidden(this, ITERATED, &Handle::undefined());
        return Ok(cx.iter_result(Handle::undefined(), true));
    }
    cx.define_hidden(this, INDEX, &Handle::integer(index as i64 + 1));
    let value = match kind.as_i32() {
        Some(k) if k == Kind::Keys as i32 => Handle::integer(index as i64),
        Some(k) if k == Kind::Values as i32 => cx.get_index(&a, index)?,
        _ => {
            let e = cx.get_index(&a, index)?;
            cx.array(vec![Handle::integer(index as i64), e])
        }
    };
    Ok(cx.iter_result(value, false))
}

/// `String.prototype[Symbol.iterator]()`: an iterator over the code points of
/// ToString(RequireObjectCoercible(this)).
pub fn string_iterator(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let s = this_string(cx, this, "String.prototype[Symbol.iterator]")?;
    let it = cx.new_object_from(Intrinsic::StringIteratorPrototype);
    cx.define_hidden(&it, STRING, &s);
    cx.define_hidden(&it, INDEX, &Handle::int(0));
    Ok(it)
}

/// `%StringIteratorPrototype%.next()`: the next code point as a string (a surrogate pair is one,
/// a lone surrogate one unit).
pub fn string_next(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let Some(s) = cx.own_data(this, STRING) else { return Err(incompatible(cx, "String Iterator", this)) };
    let Some(u) = s.as_units() else { return Ok(cx.iter_result(Handle::undefined(), true)) };
    let at = index_of(cx, this) as usize;
    if at >= u.len() {
        cx.define_hidden(this, STRING, &Handle::undefined());
        return Ok(cx.iter_result(Handle::undefined(), true));
    }
    let to = at + code_point_units(u, at);
    let c = cx.substring(&s, at, to);
    cx.define_hidden(this, INDEX, &Handle::integer(to as i64));
    Ok(cx.iter_result(c, false))
}
