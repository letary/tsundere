//! `Array`: the constructor, its statics (`isArray`, `of`, `from`) and `Array.prototype`. The
//! methods follow the spec's steps on any array-like `this` (an object with a `length`, a
//! string), not only on arrays: `Cx`'s element access is generic and takes the fast path for an
//! array itself. The methods are split by what they do: here the constructor and the first
//! methods, `array_search.rs` the ones that read (`find`, `reduce`, `includes`, ...),
//! `array_build.rs` the ones that make or move elements (`concat`, `flat`, `splice`, ...),
//! `array_sort.rs` the two sorts.
//!
//! An array keeps its holes among its elements (`object.rs`): what leaves one (`new Array(3)`,
//! `map` over an array-like with a missing index, deleting an element before the last) makes
//! it, as JS does; more than 2^24 holes added at once are a RangeError that says so. An array's
//! own last element goes as `pop` takes it, which is what `delete_index` and `set_length` do for
//! the methods that shrink one; another object's properties are deleted as `delete` does
//! (`shift` on an array-like).
//!
//! `keys`, `values` (also `[Symbol.iterator]`, the same function) and `entries` make the
//! iterators of `iterator.rs`. `Array.from` takes anything iterable through the protocol
//! (`Cx::iterate`), anything else by its indices.

use crate::array_build::{concat, copy_within, fill, flat, flat_map, reverse, shift, splice, to_reversed, to_spliced, unshift, with};
use crate::array_search::{at, every, find, find_index, find_last, find_last_index, includes, last_index_of, reduce, reduce_right, some};
use crate::array_sort::{sort, to_sorted};
use crate::iterator::{Kind, array_iterator};
use crate::{callback, coercible, relative_index, this_object, to_object};
use tsundere_core::native::{Args, Class, Cx, Handle, Intrinsic, Name, StrBuf, Table, Throw, Units, WellKnown};

pub static ARRAY: Class = Class {
    name: "Array",
    constructor: array,
    length: 1,
    prototype: &PROTOTYPE,
    statics: &STATICS,
    extends: None,
    // The prototype every array the VM makes inherits from.
    intrinsic: Some(Intrinsic::ArrayPrototype),
};

pub const STATICS: Table =
    Table { methods: &[("from", from, 1), ("isArray", is_array, 1), ("of", of, 0)], getters: &[("@@species", crate::species)], ..Table::EMPTY };

pub const PROTOTYPE: Table = Table {
    methods: &[
        ("at", at, 1),
        ("concat", concat, 1),
        ("copyWithin", copy_within, 2),
        ("entries", entries, 0),
        ("every", every, 1),
        ("fill", fill, 1),
        ("filter", filter, 1),
        ("find", find, 1),
        ("findIndex", find_index, 1),
        ("findLast", find_last, 1),
        ("findLastIndex", find_last_index, 1),
        ("flat", flat, 0),
        ("flatMap", flat_map, 1),
        ("forEach", for_each, 1),
        ("includes", includes, 1),
        ("indexOf", index_of, 1),
        ("join", join, 1),
        ("keys", keys, 0),
        ("lastIndexOf", last_index_of, 1),
        ("map", map, 1),
        ("pop", pop, 0),
        ("push", push, 1),
        ("reduce", reduce, 1),
        ("reduceRight", reduce_right, 1),
        ("reverse", reverse, 0),
        ("shift", shift, 0),
        ("slice", slice, 2),
        ("some", some, 1),
        ("sort", sort, 1),
        ("splice", splice, 2),
        ("toLocaleString", to_locale_string, 0),
        ("toReversed", to_reversed, 0),
        ("toSorted", to_sorted, 1),
        ("toSpliced", to_spliced, 2),
        ("toString", to_string, 0),
        ("unshift", unshift, 1),
        ("values", values, 0),
        ("with", with, 2),
    ],
    aliases: &[("@@iterator", "values")],
    ..Table::EMPTY
};

/// `toString()`: `this.join()`, or Object.prototype.toString when `join` is not callable. What
/// ToString of an array (ToPrimitive) calls.
pub fn to_string(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let o = to_object(cx, this)?;
    let join = cx.get(o, "join")?;
    if join.is_callable() {
        return cx.call(&join, o, &[]);
    }
    crate::object::tag_string(cx, o)
}

// ---------------------------------------------------------------------------------------------
// Steps the methods share

/// The largest array length (2^32 - 1): ArrayCreate's RangeError past it.
pub(crate) const MAX_ARRAY_LENGTH: u64 = u32::MAX as u64;

/// The largest length of an array-like (2^53 - 1): the TypeError of the methods that grow one.
pub(crate) const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;

/// What ArrayCreate(len) / ArraySpeciesCreate(o, len) allow: a RangeError past the array length
/// limit.
pub(crate) fn check_array_length(cx: &mut Cx, len: u64) -> Result<(), Throw> {
    if len > MAX_ARRAY_LENGTH {
        return Err(cx.range_error("Invalid array length"));
    }
    Ok(())
}

/// The TypeError of a method that would make an array-like longer than 2^53 - 1 (V8's text).
pub(crate) fn too_long(cx: &mut Cx) -> Throw {
    cx.type_error("Invalid array length")
}

/// A vector for `len` elements, without reserving room for an absurd length up front (the
/// length is checked; the memory is taken as the elements come).
pub(crate) fn with_capacity(len: u64) -> Vec<Handle> {
    Vec::with_capacity(len.min(1 << 16) as usize)
}

/// Set(o, "length", len, true), the last step of a method that changes `o`'s length. An array
/// only shrinks here (its elements past `len` are released); growing it would leave holes, which
/// no method does after the moves `array_build.rs` makes. Another object gets the property.
pub(crate) fn set_length(cx: &mut Cx, o: &Handle, len: u64) -> Result<(), Throw> {
    if !o.is_array() {
        return cx.set(o, Name::LENGTH, &Handle::integer(len as i64));
    }
    let mut n = cx.length_of_array_like(o)?;
    // A longer length adds holes (the VM's `length` setter).
    if len > n {
        return cx.set(o, Name::LENGTH, &Handle::integer(len as i64));
    }
    while n > len {
        cx.pop(o)?;
        n -= 1;
    }
    Ok(())
}

/// DeletePropertyOrThrow(o, k), as the methods that move elements use it: an index that is not
/// there is already deleted, and an array's last element goes (its length follows: the next
/// `set_length` finds it shortened). Another object's property is deleted (a TypeError where it
/// cannot be, a string's unit); an element before an array's last would be a hole. A dense
/// array's last element is popped (it has no holes, so its `delete` is a TypeError): the length
/// the caller sets next is the one it has then.
pub(crate) fn delete_index(cx: &mut Cx, o: &Handle, k: u64) -> Result<(), Throw> {
    if !o.is_array() {
        return cx.delete(o, &Handle::integer(k as i64));
    }
    if o.is_dense_array() && k + 1 == cx.length_of_array_like(o)? {
        cx.pop(o)?;
        return Ok(());
    }
    // The element becomes a hole; the length is the caller's to set.
    cx.delete(o, &Handle::integer(k as i64))
}

/// The value `o[k]` for a method that copies it into a new array at the same place; `None` for
/// an index `o` does not have (a hole), which the copy then does not have either
/// (`array_with_holes`).
pub(crate) fn present(cx: &mut Cx, o: &Handle, k: u64) -> Result<Option<Handle>, Throw> {
    if !cx.has_index(o, k)? {
        return Ok(None);
    }
    cx.get_index(o, k).map(Some)
}

/// A new array of `items`, with a hole for each `None`.
pub(crate) fn array_with_holes(cx: &mut Cx, items: Vec<Option<Handle>>) -> Result<Handle, Throw> {
    let holes: Vec<usize> = items.iter().enumerate().filter(|(_, v)| v.is_none()).map(|(i, _)| i).collect();
    let a = cx.array(items.into_iter().map(|v| v.unwrap_or(Handle::undefined())).collect());
    for i in holes {
        cx.delete(&a, &Handle::integer(i as i64))?;
    }
    Ok(a)
}

/// ArraySpeciesCreate(o, len) (ECMA-262 10.4.2.3): `None` for an ordinary new array (`o` is no
/// array, its `constructor` is undefined or the realm's `Array`, its species undefined or
/// null), which the method makes from its own list; else the object `new C(len)` made. A plain
/// array of the realm's asks nothing (`Cx::plain_array_species`): that path costs a few loads.
#[inline(always)]
pub(crate) fn array_species_create(cx: &mut Cx, o: &Handle, len: u64) -> Result<Option<Handle>, Throw> {
    // A proxy of an array is an array here (IsArray): its `constructor` is asked, through it.
    if cx.plain_array_species(o, array) || !cx.is_array(o)? {
        return Ok(None);
    }
    species_of(cx, o, len)
}

/// `array_species_create` of an array that asks: the spec's steps.
#[inline(never)]
fn species_of(cx: &mut Cx, o: &Handle, len: u64) -> Result<Option<Handle>, Throw> {
    let mut c = cx.get(o, Name::CONSTRUCTOR)?;
    if c.is_object() {
        c = cx.get_key(&c, &Handle::well_known(WellKnown::Species))?;
        if c.is_null() {
            c = Handle::undefined();
        }
    }
    if c.is_undefined() || cx.is_native(&c, array) {
        return Ok(None);
    }
    if !cx.is_constructor(&c) {
        return Err(cx.type_error("object.constructor[Symbol.species] is not a constructor"));
    }
    Ok(Some(cx.construct(&c, &[Handle::integer(len as i64)], &c)?))
}

/// Whether a method that makes a new array makes an ordinary one of `this` with nothing to ask:
/// an object that is no array, or an array whose species is `Array` for certain
/// (`Cx::plain_array_species`). No JS runs, so the answer can come before the spec's first step:
/// the method then takes its own fast path, and anything else the spec's steps (`Out`). A proxy
/// is not one: it may stand for an array (`Cx::is_array`), and reading it runs its traps.
#[inline(always)]
pub(crate) fn plain_receiver(cx: &mut Cx, this: &Handle) -> bool {
    if this.is_array() {
        return cx.plain_array_species(this, array);
    }
    this.is_object() && this.proxy_target().is_none()
}

/// Where a method puts what it makes: its own list of elements (with holes), made an ordinary
/// array at the end, or the object its species made (`array_species_create`), on which each
/// element is defined as it comes (CreateDataPropertyOrThrow), in order, a hole left out.
pub(crate) enum Out {
    /// The elements, and where the holes are (an undefined in their place until the end).
    Plain(Vec<Handle>, Vec<usize>),
    Species(Handle, u64),
}

impl Out {
    /// ArraySpeciesCreate(o, len).
    #[inline(always)]
    pub(crate) fn new(cx: &mut Cx, o: &Handle, len: u64) -> Result<Out, Throw> {
        Ok(match array_species_create(cx, o, len)? {
            None => Out::Plain(Vec::new(), Vec::new()),
            Some(a) => Out::Species(a, 0),
        })
    }

    /// The next element (a hole for `None`).
    pub(crate) fn push(&mut self, cx: &mut Cx, v: Option<Handle>) -> Result<(), Throw> {
        match self {
            Out::Plain(items, holes) => match v {
                Some(v) => items.push(v),
                None => {
                    holes.push(items.len());
                    items.push(Handle::undefined());
                }
            },
            Out::Species(a, n) => {
                if let Some(v) = v {
                    cx.create_data_property(a, &Handle::integer(*n as i64), &v)?;
                }
                *n += 1;
            }
        }
        Ok(())
    }

    /// How many elements came so far.
    pub(crate) fn len(&self) -> u64 {
        match self {
            Out::Plain(items, _) => items.len() as u64,
            Out::Species(_, n) => *n,
        }
    }

    /// The result; `set_length`: a species' object gets `length` (Set, throwing), as `concat`,
    /// `slice` and `splice` give it.
    pub(crate) fn finish(self, cx: &mut Cx, set_length: bool) -> Result<Handle, Throw> {
        match self {
            Out::Plain(items, holes) => {
                let a = cx.array(items);
                for i in holes {
                    cx.delete(&a, &Handle::integer(i as i64))?;
                }
                Ok(a)
            }
            Out::Species(a, n) => {
                if set_length {
                    cx.set(&a, Name::LENGTH, &Handle::integer(n as i64))?;
                }
                Ok(a)
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The constructor and its statics

/// `Array(...items)` and `new Array(...items)` (the same): an array of the items. One number
/// argument is a length instead (a RangeError unless it is a valid one), and an array of that
/// many holes is not representable unless it is 0.
pub fn array(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    if args.len() == 1
        && let Some(len) = args.get(0).as_f64()
    {
        // ToUint32(len) must be len itself (-0 is 0).
        if !(len >= 0.0 && len <= MAX_ARRAY_LENGTH as f64 && len.trunc() == len) {
            return Err(cx.range_error("Invalid array length"));
        }
        // That many holes, made at once (more than the VM makes in one go: as JS makes them,
        // which the VM refuses).
        if let Some(a) = cx.array_of_holes(len as u64) {
            return crate::for_new_target(cx, &ARRAY, a);
        }
        let a = cx.array(Vec::new());
        let a = crate::for_new_target(cx, &ARRAY, a)?;
        cx.set(&a, Name::LENGTH, &Handle::number(len))?;
        return Ok(a);
    }
    let a = cx.array(args.iter().cloned().collect());
    crate::for_new_target(cx, &ARRAY, a)
}

/// `Array.isArray(arg)`.
pub fn is_array(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    Ok(Handle::bool(cx.is_array(args.get(0))?))
}

/// `Array.of(...items)`: an array of the items, whatever their number.
pub fn of(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let items = cx.array(args.iter().cloned().collect());
    made_by(cx, this, items)
}

/// What `Array.from` and `Array.of` return when they are called on another constructor (a
/// subclass: `Stack.from(xs)`): a `new this()` given the elements of `items`, an array just
/// made. On `Array` itself, the usual call, `items` as it is.
fn made_by(cx: &mut Cx, this: &Handle, items: Handle) -> Result<Handle, Throw> {
    if !cx.is_constructor(this) || cx.is_native(this, array) {
        return Ok(items);
    }
    let out = cx.construct(this, &[], this)?;
    let n = cx.length_of_array_like(&items)?;
    for i in 0..n {
        let v = cx.get_index(&items, i)?;
        cx.set_index(&out, i, &v)?;
    }
    cx.set(&out, Name::LENGTH, &Handle::integer(n as i64))?;
    Ok(out)
}

/// `Array.from(items, mapfn, thisArg)`: an array of the items, each through `mapfn(value,
/// index)` when one is given. What has a `[Symbol.iterator]` is iterated (`Cx::iterate`: an array
/// or a string with the realm's method by the VM's walk, an array's length read again at each
/// step, a string by code point; an iterator closed when `mapfn` throws); anything else is read
/// as an array-like.
pub fn from(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let items = from_items(cx, args)?;
    made_by(cx, this, items)
}

fn from_items(cx: &mut Cx, args: Args) -> Result<Handle, Throw> {
    let items = args.get(0);
    let mapfn = args.get(1);
    let f = if mapfn.is_undefined() { None } else { Some(callback(cx, mapfn)?) };
    let this_arg = args.get(2);
    if items.is_nullish() {
        let what = cx.describe(items);
        return Err(cx.type_error(&format!("{what} is not iterable (cannot read property Symbol(Symbol.iterator))")));
    }
    let mapped = |cx: &mut Cx, v: Handle, k: u64| -> Result<Handle, Throw> {
        match f {
            Some(f) => cx.call(f, this_arg, &[v, Handle::integer(k as i64)]),
            None => Ok(v),
        }
    };
    // A typed array whose iteration runs no code: its elements at once.
    if f.is_none()
        && let Some(a) = cx.array_of_typed(items)
    {
        return Ok(a);
    }
    let mut out = Vec::new();
    let method = cx.get_key(items, &Handle::well_known(WellKnown::Iterator))?;
    if !method.is_nullish() {
        if !method.is_callable() {
            return Err(cx.type_error(
                "%Array%.from requires that the property of the first argument, items[Symbol.iterator], when exists, be a function",
            ));
        }
        cx.iterate(items, method, |cx, v| {
            let k = out.len() as u64;
            out.push(mapped(cx, v, k)?);
            Ok(true)
        })?;
        return Ok(cx.array(out));
    }
    // ToObject: a number or a boolean has no length, and makes [].
    let len = cx.length_of_array_like(items)?;
    check_array_length(cx, len)?;
    for k in 0..len {
        let v = cx.get_index(items, k)?;
        out.push(mapped(cx, v, k)?);
    }
    Ok(cx.array(out))
}

/// The units of the code point at `i` (a surrogate pair is two): what a string's iterator
/// yields.
pub(crate) fn code_point_units(u: Units, i: usize) -> usize {
    let lead = (0xd800..0xdc00).contains(&u.at(i));
    if lead && i + 1 < u.len() && (0xdc00..0xe000).contains(&u.at(i + 1)) { 2 } else { 1 }
}

// ---------------------------------------------------------------------------------------------
// Array.prototype: the first methods

/// `values()`, also `[Symbol.iterator]()`: an iterator over the elements of ToObject(this).
pub fn values(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let o = to_object(cx, this)?;
    Ok(array_iterator(cx, o, Kind::Values))
}

/// `keys()`: an iterator over the indices of ToObject(this).
pub fn keys(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let o = to_object(cx, this)?;
    Ok(array_iterator(cx, o, Kind::Keys))
}

/// `entries()`: an iterator over `[index, element]` of ToObject(this).
pub fn entries(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let o = to_object(cx, this)?;
    Ok(array_iterator(cx, o, Kind::Entries))
}

/// `forEach(callbackfn, thisArg)`: calls `callbackfn(element, index, o)` for each index present,
/// up to the length read before the first call.
pub fn for_each(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let t = this_object(cx, this, "Array.prototype.forEach")?;
    let o = t.read();
    let len = cx.length_of_array_like(o)?;
    let f = callback(cx, args.get(0))?;
    let this_arg = args.get(1);
    for k in 0..len {
        if cx.has_index(o, k)? {
            let v = cx.get_index(o, k)?;
            cx.call(f, this_arg, &[v, Handle::integer(k as i64), t.object().clone()])?;
        }
    }
    Ok(Handle::undefined())
}

/// `map(callbackfn, thisArg)`: a new array of `callbackfn(element, index, o)`.
pub fn map(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    if !plain_receiver(cx, this) {
        return map_species(cx, this, args);
    }
    let len = cx.length_of_array_like(this)?;
    let f = callback(cx, args.get(0))?;
    check_array_length(cx, len)?;
    let this_arg = args.get(1);
    let mut out = Vec::new();
    for k in 0..len {
        // A hole is not visited and stays one.
        let mapped = match present(cx, this, k)? {
            Some(v) => Some(cx.call(f, this_arg, &[v, Handle::integer(k as i64), this.clone()])?),
            None => None,
        };
        out.push(mapped);
    }
    array_with_holes(cx, out)
}

/// `map` of a receiver that is a primitive, or an array whose species may not be `Array`.
fn map_species(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let t = this_object(cx, this, "Array.prototype.map")?;
    let o = t.read();
    let len = cx.length_of_array_like(o)?;
    let f = callback(cx, args.get(0))?;
    check_array_length(cx, len)?;
    let this_arg = args.get(1);
    let mut out = Out::new(cx, o, len)?;
    for k in 0..len {
        // A hole is not visited and stays one.
        let mapped = match present(cx, o, k)? {
            Some(v) => Some(cx.call(f, this_arg, &[v, Handle::integer(k as i64), t.object().clone()])?),
            None => None,
        };
        out.push(cx, mapped)?;
    }
    out.finish(cx, false)
}

/// `filter(callbackfn, thisArg)`: a new array of the elements for which `callbackfn(element,
/// index, o)` is truthy.
pub fn filter(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    if !plain_receiver(cx, this) {
        return filter_species(cx, this, args);
    }
    let len = cx.length_of_array_like(this)?;
    let f = callback(cx, args.get(0))?;
    let this_arg = args.get(1);
    let mut out = Vec::new();
    for k in 0..len {
        if cx.has_index(this, k)? {
            let v = cx.get_index(this, k)?;
            if cx.call(f, this_arg, &[v.clone(), Handle::integer(k as i64), this.clone()])?.to_boolean() {
                out.push(v);
            }
        }
    }
    Ok(cx.array(out))
}

/// `filter` of a receiver that is a primitive, or an array whose species may not be `Array`.
fn filter_species(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let t = this_object(cx, this, "Array.prototype.filter")?;
    let o = t.read();
    let len = cx.length_of_array_like(o)?;
    let f = callback(cx, args.get(0))?;
    let this_arg = args.get(1);
    let mut out = Out::new(cx, o, 0)?;
    for k in 0..len {
        if cx.has_index(o, k)? {
            let v = cx.get_index(o, k)?;
            if cx.call(f, this_arg, &[v.clone(), Handle::integer(k as i64), t.object().clone()])?.to_boolean() {
                out.push(cx, Some(v))?;
            }
        }
    }
    out.finish(cx, false)
}

/// `indexOf(searchElement, fromIndex)`: the first index from `fromIndex` (from the end when
/// negative) whose element is `=== searchElement`, or -1. NaN is never found.
pub fn index_of(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = coercible(cx, this, "Array.prototype.indexOf")?;
    let len = cx.length_of_array_like(o)?;
    if len == 0 {
        return Ok(Handle::int(-1));
    }
    let n = cx.to_integer_or_infinity(args.get(1))?;
    // +Infinity is past every index; a negative start counts from the end and stops at 0.
    let mut k = if n >= 0.0 { if n >= len as f64 { len } else { n as u64 } } else { (len as f64 + n).max(0.0) as u64 };
    let search = args.get(0);
    while k < len {
        if cx.has_index(o, k)? && search.strict_equals(&cx.get_index(o, k)?) {
            return Ok(Handle::integer(k as i64));
        }
        k += 1;
    }
    Ok(Handle::int(-1))
}

/// `join(separator)`: ToString of each element (undefined and null as ""), separated by
/// `separator` ("," when undefined). An array met again inside its own join is "".
pub fn join(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = to_object(cx, this)?;
    let len = cx.length_of_array_like(o)?;
    let separator = if args.get(0).is_undefined() { cx.string(",")? } else { cx.to_string(args.get(0))? };
    let sep = separator.as_units().expect("ToString makes a string");
    let Some(_guard) = cx.cycle_guard(o) else { return cx.string("") };
    let mut out = StrBuf::default();
    for k in 0..len {
        if k > 0 {
            out.push_units(sep);
        }
        let e = cx.get_index(o, k)?;
        if !e.is_nullish() {
            cx.append_string(&mut out, &e)?;
        }
    }
    cx.string_from(&out)
}

/// `toLocaleString()`: each element's `toLocaleString()` (undefined and null as ""), joined by
/// ",": the separator and the arguments of an engine without `Intl` (none are passed on).
pub fn to_locale_string(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let o = to_object(cx, this)?;
    let len = cx.length_of_array_like(o)?;
    locale_join(cx, o, len)
}

/// The loop of `toLocaleString` over `len` elements of `o` (an array-like, a typed array).
pub(crate) fn locale_join(cx: &mut Cx, o: &Handle, len: u64) -> Result<Handle, Throw> {
    let Some(_guard) = cx.cycle_guard(o) else { return cx.string("") };
    let mut out = StrBuf::default();
    for k in 0..len {
        if k > 0 {
            out.push_str(",");
        }
        let e = cx.get_index(o, k)?;
        if e.is_nullish() {
            continue;
        }
        let f = cx.get(&e, "toLocaleString")?;
        if !f.is_callable() {
            let what = cx.describe(&f);
            return Err(cx.type_error(&format!("{what} is not a function")));
        }
        let s = cx.call(&f, &e, &[])?;
        cx.append_string(&mut out, &s)?;
    }
    cx.string_from(&out)
}

/// `pop()`: removes the last element and returns it; undefined on an empty array. On an
/// array-like, the last index is read, deleted, and `length` set to it.
pub fn pop(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let t = this_object(cx, this, "")?;
    let o = t.read();
    if o.is_array() {
        return cx.pop(o);
    }
    let len = cx.length_of_array_like(o)?;
    if len == 0 {
        set_length(cx, o, 0)?;
        return Ok(Handle::undefined());
    }
    let v = cx.get_index(o, len - 1)?;
    delete_index(cx, o, len - 1)?;
    set_length(cx, o, len - 1)?;
    Ok(v)
}

/// `push(...items)`: appends the items in order and returns the new length.
pub fn push(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let t = this_object(cx, this, "")?;
    let o = t.read();
    Ok(Handle::integer(cx.push(o, args.as_slice())? as i64))
}

/// `slice(start, end)`: a new array of the elements from `start` to `end`, each relative to the
/// end when negative; an undefined `end` is the length.
pub fn slice(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = to_object(cx, this)?;
    let len = cx.length_of_array_like(o)?;
    let from = relative_index(cx, args.get(0), len)?;
    let to = if args.get(1).is_undefined() { len } else { relative_index(cx, args.get(1), len)? };
    check_array_length(cx, to.saturating_sub(from))?;
    if plain_receiver(cx, o) {
        // An array without holes: its elements copied at once.
        if let Some(a) = cx.slice_holeless(o, from, to) {
            return Ok(a);
        }
        let mut out = Vec::new();
        for k in from..to {
            out.push(present(cx, o, k)?);
        }
        return array_with_holes(cx, out);
    }
    let mut out = Out::new(cx, o, to.saturating_sub(from))?;
    for k in from..to {
        let v = present(cx, o, k)?;
        out.push(cx, v)?;
    }
    out.finish(cx, true)
}
