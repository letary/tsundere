//! The typed arrays (`Float32Array`, ...): their classes, their common prototype
//! %TypedArray%.prototype, the constructors and the statics `of` and `from`. The cells and the
//! element access are the VM's (`tsundere_core`'s `typedarray.rs`); the methods that make or order a
//! typed array are `typedarray_order.rs`'s, `ArrayBuffer` and `DataView` are `buffer.rs`'s.
//!
//! %TypedArray%.prototype lists the methods of `Array.prototype` that only read their receiver
//! or write its existing elements: they are written against any array-like, and a typed array is
//! one; each is behind ValidateTypedArray here (`validated!`). What a typed array does
//! differently is here and in `typedarray_order.rs`. Each class's prototype inherits from it and
//! has its `BYTES_PER_ELEMENT`; `[Symbol.toStringTag]` is its getter, which names the receiver's
//! type. %TypedArray%, the constructors' common parent, carries `of` and `from`; no global names
//! it (`Global::Hidden`). Not here: a subclass of a typed array, resizable buffers.

use crate::{array, array_build, array_search, callback, message_text, typedarray_order};
use tsundere_core::native::{Args, Class, Cx, Elem, Handle, Intrinsic, MAX_BYTES, NativeFn, Table, Throw, WellKnown};

pub use crate::buffer::ARRAY_BUFFER;

/// %TypedArray%.prototype: the methods every typed array has.
pub const TYPED_ARRAY_PROTOTYPE: Table = Table {
    methods: &[
        ("at", at, 1),
        ("copyWithin", typedarray_order::copy_within, 2),
        ("entries", entries, 0),
        ("every", every, 1),
        ("fill", fill, 1),
        ("filter", typedarray_order::filter, 1),
        ("find", find, 1),
        ("findIndex", find_index, 1),
        ("findLast", find_last, 1),
        ("findLastIndex", find_last_index, 1),
        ("forEach", for_each, 1),
        ("includes", includes, 1),
        ("indexOf", index_of, 1),
        ("join", join, 1),
        ("keys", keys, 0),
        ("lastIndexOf", last_index_of, 1),
        ("map", typedarray_order::map, 1),
        ("reduce", reduce, 1),
        ("reduceRight", reduce_right, 1),
        ("reverse", reverse, 0),
        ("set", set, 1),
        ("slice", slice, 2),
        ("some", some, 1),
        ("sort", typedarray_order::sort, 1),
        ("subarray", subarray, 2),
        ("toLocaleString", to_locale_string, 0),
        ("toReversed", typedarray_order::to_reversed, 0),
        ("toSorted", typedarray_order::to_sorted, 1),
        ("toString", array::to_string, 0),
        ("values", values, 0),
        ("with", typedarray_order::with, 2),
    ],
    aliases: &[("@@iterator", "values")],
    getters: &[
        ("@@toStringTag", to_string_tag),
        ("buffer", get_buffer),
        ("byteLength", get_byte_length),
        ("byteOffset", get_byte_offset),
        ("length", get_length),
    ],
    ..Table::EMPTY
};

/// The methods %TypedArray%.prototype shares with `Array.prototype`, each behind
/// ValidateTypedArray: a receiver that is no typed array is a TypeError before anything else
/// (the argument checks, a callback) happens.
macro_rules! validated {
    ($($name:ident => $f:path;)*) => {$(
        fn $name(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
            this_typed(cx, this)?;
            $f(cx, this, args)
        }
    )*};
}

validated! {
    at => array_search::at;
    entries => array::entries;
    every => array_search::every;
    find => array_search::find;
    find_index => array_search::find_index;
    find_last => array_search::find_last;
    find_last_index => array_search::find_last_index;
    for_each => array::for_each;
    includes => array_search::includes;
    index_of => array::index_of;
    join => array::join;
    keys => array::keys;
    last_index_of => array_search::last_index_of;
    reduce => array_search::reduce;
    reduce_right => array_search::reduce_right;
    reverse => array_build::reverse;
    some => array_search::some;
    values => array::values;
}

/// The accessors JS has on %TypedArray%.prototype. A typed array answers these four names
/// itself, before its prototype is asked (the VM reads them off the cell), so a getter runs
/// only when called on its own: on a typed array it reads the same name, on anything else it
/// is the TypeError.
fn own(cx: &mut Cx, this: &Handle, name: &'static str) -> Result<Handle, Throw> {
    if cx.typed_array_info(this).is_none() {
        return Err(cx.type_error("this is not a typed array."));
    }
    cx.get(this, name)
}

pub fn get_buffer(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    own(cx, this, "buffer")
}

pub fn get_byte_length(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    own(cx, this, "byteLength")
}

pub fn get_byte_offset(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    own(cx, this, "byteOffset")
}

pub fn get_length(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    own(cx, this, "length")
}

/// `toLocaleString()`: `Array.prototype.toLocaleString`'s loop over a typed array's elements, its
/// own length (a TypeError on anything else).
pub fn to_locale_string(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let Some((_, len)) = cx.typed_array_info(this) else { return Err(cx.type_error("this is not a typed array.")) };
    array::locale_join(cx, this, len as u64)
}

/// %TypedArray%: the constructor the nine inherit from (`from`, `of` and `[Symbol.species]` are
/// its), whose prototype is %TypedArray%.prototype; no program names it but through
/// `Object.getPrototypeOf(Int8Array)` (`Global::Hidden`). It cannot be called or constructed.
pub static TYPED_ARRAY: Class = Class {
    name: "TypedArray",
    constructor: typed_array,
    length: 0,
    prototype: &TYPED_ARRAY_PROTOTYPE,
    statics: &Table { methods: &[("from", from, 1), ("of", of, 0)], getters: &[("@@species", crate::species)], ..Table::EMPTY },
    extends: None,
    intrinsic: Some(Intrinsic::TypedArrayPrototype),
};

/// `%TypedArray%()`: always a TypeError.
fn typed_array(cx: &mut Cx, _this: &Handle, _args: Args) -> Result<Handle, Throw> {
    Err(cx.type_error("Abstract class TypedArray not directly constructable"))
}

/// The statics every typed array's constructor has of its own (the rest it inherits).
macro_rules! statics {
    ($elem:ident) => {
        &Table { numbers: &[("BYTES_PER_ELEMENT", Elem::$elem.size() as f64)], ..Table::EMPTY }
    };
}

macro_rules! typed {
    ($STATIC:ident, $ctor:ident, $name:literal, $elem:ident) => {
        pub static $STATIC: Class = Class {
            name: $name,
            constructor: $ctor,
            length: 3,
            prototype: &Table { numbers: &[("BYTES_PER_ELEMENT", Elem::$elem.size() as f64)], ..Table::EMPTY },
            statics: statics!($elem),
            extends: Some(Intrinsic::TypedArrayPrototype),
            intrinsic: None,
        };

        pub fn $ctor(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
            let t = construct(cx, &$STATIC, Elem::$elem, args)?;
            crate::for_new_target(cx, &$STATIC, t)
        }
    };
}

typed!(INT8_ARRAY, int8_array, "Int8Array", Int8);
typed!(UINT8_ARRAY, uint8_array, "Uint8Array", Uint8);
typed!(UINT8_CLAMPED_ARRAY, uint8_clamped_array, "Uint8ClampedArray", Uint8Clamped);
typed!(INT16_ARRAY, int16_array, "Int16Array", Int16);
typed!(UINT16_ARRAY, uint16_array, "Uint16Array", Uint16);
typed!(INT32_ARRAY, int32_array, "Int32Array", Int32);
typed!(UINT32_ARRAY, uint32_array, "Uint32Array", Uint32);
typed!(FLOAT32_ARRAY, float32_array, "Float32Array", Float32);
typed!(FLOAT64_ARRAY, float64_array, "Float64Array", Float64);
typed!(BIGINT64_ARRAY, bigint64_array, "BigInt64Array", BigInt64);
typed!(BIGUINT64_ARRAY, biguint64_array, "BigUint64Array", BigUint64);

/// The element types, each with its constructor.
const CONSTRUCTORS: [(Elem, NativeFn); Elem::ALL.len()] = [
    (Elem::Int8, int8_array),
    (Elem::Uint8, uint8_array),
    (Elem::Uint8Clamped, uint8_clamped_array),
    (Elem::Int16, int16_array),
    (Elem::Uint16, uint16_array),
    (Elem::Int32, int32_array),
    (Elem::Uint32, uint32_array),
    (Elem::Float32, float32_array),
    (Elem::Float64, float64_array),
    (Elem::BigInt64, bigint64_array),
    (Elem::BigUint64, biguint64_array),
];

/// The class of the typed arrays of an element type.
pub(crate) fn class_of(elem: Elem) -> &'static Class {
    match elem {
        Elem::Int8 => &INT8_ARRAY,
        Elem::Uint8 => &UINT8_ARRAY,
        Elem::Uint8Clamped => &UINT8_CLAMPED_ARRAY,
        Elem::Int16 => &INT16_ARRAY,
        Elem::Uint16 => &UINT16_ARRAY,
        Elem::Int32 => &INT32_ARRAY,
        Elem::Uint32 => &UINT32_ARRAY,
        Elem::Float32 => &FLOAT32_ARRAY,
        Elem::Float64 => &FLOAT64_ARRAY,
        Elem::BigInt64 => &BIGINT64_ARRAY,
        Elem::BigUint64 => &BIGUINT64_ARRAY,
    }
}

/// V8's TypeError where elements of one content type would go into a typed array of the other
/// (a `BigInt64Array`'s into a `Float64Array`, or the reverse): `new T(typedArray)`, `set`, a
/// species constructor's array of the other content type.
pub(crate) const MIX: &str = "Cannot mix BigInt and other types, use explicit conversions";

/// The TypeError of a typed array whose elements are of the other content type than `elem`'s
/// (`Elem::is_bigint`), when `other` is one. Out of line: the callers ask it off their fast paths.
#[inline(never)]
pub(crate) fn same_content(cx: &mut Cx, elem: Elem, other: &Handle) -> Result<(), Throw> {
    match cx.typed_array_info(other) {
        Some((e, _)) if e.is_bigint() != elem.is_bigint() => Err(cx.type_error(MIX)),
        _ => Ok(()),
    }
}

/// What a value converts to before it is stored into a typed array of `elem` (the value a
/// `fill` or a `with` stores): ToBigInt for the BigInts' types, ToNumber for the others.
pub(crate) fn to_element(cx: &mut Cx, elem: Elem, v: &Handle) -> Result<Handle, Throw> {
    if elem.is_bigint() { cx.to_bigint(v) } else { Ok(Handle::number(cx.to_number(v)?)) }
}

/// ToIndex of `v` as a count of elements of `size` bytes, within what a buffer can hold.
pub(crate) fn byte_count(cx: &mut Cx, v: &Handle, size: usize) -> Result<usize, Throw> {
    let n = cx.to_integer_or_infinity(v)?;
    if !(0.0..=(MAX_BYTES / size) as f64).contains(&n) {
        return Err(cx.range_error("Array buffer allocation failed"));
    }
    Ok(n as usize)
}

/// A new typed array of `len` zero elements whose bytes are its own (`Cx::new_typed_array`: in its
/// cell when they fit, its buffer made when asked for).
pub(crate) fn fresh(cx: &mut Cx, elem: Elem, len: usize) -> Result<Handle, Throw> {
    if len > MAX_BYTES / elem.size() {
        return Err(cx.range_error("Array buffer allocation failed"));
    }
    cx.new_typed_array(class_of(elem), elem, len)
}

/// A new typed array of `elem` holding `values`, converted one by one.
pub(crate) fn of_values(cx: &mut Cx, elem: Elem, values: &[Handle]) -> Result<Handle, Throw> {
    let t = fresh(cx, elem, values.len())?;
    if cx.store_numbers(&t, 0, values) {
        return Ok(t);
    }
    for (i, v) in values.iter().enumerate() {
        cx.set_index(&t, i as u64, v)?;
    }
    Ok(t)
}

/// `new T()`, `new T(length)`, `new T(buffer, byteOffset?, length?)`, `new T(typedArray |
/// iterable | arrayLike)`. Not as JS has it: a typed array of the same type is copied by its values
/// (a NaN is the canonical one), not by its bytes.
fn construct(cx: &mut Cx, class: &'static Class, elem: Elem, args: Args) -> Result<Handle, Throw> {
    if !cx.is_construct() {
        return Err(cx.type_error(&format!("Constructor {} requires 'new'", class.name)));
    }
    let first = args.get(0);
    if !first.is_object() {
        let len = byte_count(cx, first, elem.size())?;
        return fresh(cx, elem, len);
    }
    if let Some(bytes) = cx.array_buffer_len(first) {
        let offset = byte_count(cx, args.get(1), 1)?;
        if offset % elem.size() != 0 {
            return Err(cx.range_error(&format!("start offset of {} should be a multiple of {}", class.name, elem.size())));
        }
        if offset > bytes {
            return Err(cx.range_error(&format!("Start offset {offset} is outside the bounds of the buffer")));
        }
        let len = if args.get(2).is_undefined() {
            if (bytes - offset) % elem.size() != 0 {
                return Err(cx.range_error(&format!("byte length of {} should be a multiple of {}", class.name, elem.size())));
            }
            (bytes - offset) / elem.size()
        } else {
            byte_count(cx, args.get(2), elem.size())?
        };
        return match cx.typed_array(class, elem, first, offset, len) {
            Some(t) => Ok(t),
            None => Err(cx.range_error(&format!("Invalid typed array length: {len}"))),
        };
    }
    // A typed array's elements, read where they are, never through its iterator
    // (InitializeTypedArrayFromTypedArray), each converted as its value is; an array's numbers
    // at once when iterating it runs no code.
    if let Some((_, n)) = cx.typed_array_info(first) {
        if n > MAX_BYTES / elem.size() {
            return Err(cx.range_error("Array buffer allocation failed"));
        }
        same_content(cx, elem, first)?;
        return Ok(cx.typed_array_from(class, elem, first, false).expect("a typed array's elements of the same content type"));
    }
    if let Some(t) = cx.typed_array_from(class, elem, first, true) {
        return Ok(t);
    }
    // The values of an iterable (an array's, another typed array's, a generator's), or of an
    // array-like, converted one by one.
    let values = list(cx, first, "TypedArray's constructor")?;
    of_values(cx, elem, &values)
}

/// The values of an iterable or an array-like, in order (V8's TypeError for undefined and null).
/// A `[Symbol.iterator]` that is neither nullish nor callable is GetMethod's TypeError (V8's
/// message names `caller`).
fn list(cx: &mut Cx, source: &Handle, caller: &str) -> Result<Vec<Handle>, Throw> {
    let mut values = Vec::new();
    match iterator_method(cx, source, caller)? {
        Some(method) => cx.iterate(source, method, |_, v| {
            values.push(v);
            Ok(true)
        })?,
        None => {
            let len = cx.length_of_array_like(source)?;
            for i in 0..len {
                values.push(cx.get_index(source, i)?);
            }
        }
    }
    Ok(values)
}

/// GetMethod(source, @@iterator) for `list` and `from`: `None` when `source` is no iterable (an
/// array-like), V8's TypeError for undefined and null and for a method that is not callable.
fn iterator_method(cx: &mut Cx, source: &Handle, caller: &str) -> Result<Option<Handle>, Throw> {
    if source.is_nullish() {
        let what = cx.describe(source);
        return Err(cx.type_error(&format!("{what} is not iterable (cannot read property Symbol(Symbol.iterator))")));
    }
    let method = cx.get_key(source, &Handle::well_known(WellKnown::Iterator))?;
    if method.is_nullish() {
        return Ok(None);
    }
    if !method.is_callable() {
        return Err(cx.type_error(&format!("{caller} requires that the property of the first argument, items[Symbol.iterator], when exists, be a function")));
    }
    Ok(Some(method))
}

/// What makes the typed arrays of `of` and `from`: one of the realm's constructors, whose arrays
/// are made directly; %TypedArray% itself, whose construction is the TypeError the caller raises
/// when it comes to make the array (after it read the source); or any other constructor (a
/// subclass, a function of the program's), which is called (TypedArrayCreateFromConstructor).
#[derive(Clone, Copy)]
enum Maker {
    Elem(Elem),
    Abstract,
    Ctor,
}

/// The `Maker` of `this` (the constructor `of` or `from` is called on): a TypeError when it is
/// no constructor.
fn maker(cx: &mut Cx, this: &Handle) -> Result<Maker, Throw> {
    for (elem, f) in CONSTRUCTORS {
        if cx.is_native(this, f) {
            return Ok(Maker::Elem(elem));
        }
    }
    if cx.is_native(this, typed_array) {
        return Ok(Maker::Abstract);
    }
    if cx.is_constructor(this) {
        return Ok(Maker::Ctor);
    }
    let text = message_text(cx, this)?;
    Err(cx.type_error(&format!("{text} is not a constructor")))
}

/// TypedArrayCreateFromConstructor's refusal of %TypedArray% (`maker` gave `Abstract`); the element
/// type of one of the realm's constructors.
fn abstract_class(cx: &mut Cx, made: Maker) -> Result<Elem, Throw> {
    match made {
        Maker::Elem(elem) => Ok(elem),
        _ => Err(cx.type_error("Abstract class TypedArray not directly constructable")),
    }
}

/// `T.of(...items)`: a typed array of `this`'s type holding the arguments. Another constructor
/// is called with the count, and the items set one by one on what it made.
pub fn of(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let made = maker(cx, this)?;
    if let Maker::Ctor = made {
        let items = args.as_slice();
        let t = construct_result(cx, this, &[Handle::integer(items.len() as i64)], Some(items.len()))?;
        for (k, v) in items.iter().enumerate() {
            cx.set_index(&t, k as u64, v)?;
        }
        return Ok(t);
    }
    let elem = abstract_class(cx, made)?;
    of_values(cx, elem, args.as_slice())
}

/// `T.from(source, mapFn, thisArg)`: a typed array of `this`'s type holding the values of an
/// iterable or an array-like, each through `mapFn(value, index)` when it is given.
pub fn from(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let made = maker(cx, this)?;
    let map = args.get(1);
    let map = if map.is_undefined() { None } else { Some(callback(cx, map)?) };
    if let Maker::Ctor = made {
        return from_constructor(cx, this, args.get(0), map, args.get(2));
    }
    let elem = match made {
        Maker::Elem(e) => Some(e),
        _ => None,
    };
    // An array's or a typed array's numbers, when iterating it runs no code: at once.
    if map.is_none()
        && let Some(e) = elem
        && let Some(t) = cx.typed_array_from(class_of(e), e, args.get(0), true)
    {
        return Ok(t);
    }
    let values = list(cx, args.get(0), "%TypedArray%.from")?;
    let elem = abstract_class(cx, made)?;
    let t = fresh(cx, elem, values.len())?;
    if map.is_none() && cx.store_numbers(&t, 0, &values) {
        return Ok(t);
    }
    for (k, v) in values.into_iter().enumerate() {
        let v = match map {
            Some(f) => cx.call(f, args.get(2), &[v, Handle::integer(k as i64)])?,
            None => v,
        };
        cx.set_index(&t, k as u64, &v)?;
    }
    Ok(t)
}

/// `from` on a constructor that is not one of the realm's, in the spec's order: an iterable's
/// values are listed, then the constructor is called with their count
/// (TypedArrayCreateFromConstructor); an array-like's length is read, the constructor called,
/// then each element read, mapped and set in turn.
fn from_constructor(cx: &mut Cx, c: &Handle, source: &Handle, map: Option<&Handle>, this_arg: &Handle) -> Result<Handle, Throw> {
    let mapped = |cx: &mut Cx, v: Handle, k: u64| match map {
        Some(f) => cx.call(f, this_arg, &[v, Handle::integer(k as i64)]),
        None => Ok(v),
    };
    if let Some(method) = iterator_method(cx, source, "%TypedArray%.from")? {
        let mut values = Vec::new();
        cx.iterate(source, method, |_, v| {
            values.push(v);
            Ok(true)
        })?;
        let t = construct_result(cx, c, &[Handle::integer(values.len() as i64)], Some(values.len()))?;
        for (k, v) in values.into_iter().enumerate() {
            let v = mapped(cx, v, k as u64)?;
            cx.set_index(&t, k as u64, &v)?;
        }
        return Ok(t);
    }
    let len = cx.length_of_array_like(source)?;
    let t = construct_result(cx, c, &[Handle::integer(len as i64)], Some(len as usize))?;
    for k in 0..len {
        let v = cx.get_index(source, k)?;
        let v = mapped(cx, v, k)?;
        cx.set_index(&t, k, &v)?;
    }
    Ok(t)
}

/// `get [Symbol.toStringTag]`: the name of the receiver's type, undefined for anything but a
/// typed array.
fn to_string_tag(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    match cx.typed_array_info(this) {
        Some((elem, _)) => cx.string(elem.name()),
        None => Ok(Handle::undefined()),
    }
}

/// The element type and the length of the typed array `this`, or V8's TypeError for most of
/// the methods.
pub(crate) fn this_typed(cx: &mut Cx, this: &Handle) -> Result<(Elem, usize), Throw> {
    match cx.typed_array_info(this) {
        Some(info) => Ok(info),
        None => Err(cx.type_error("this is not a typed array.")),
    }
}

/// `this_typed` with the TypeError V8 gives the methods it names (`sort`, `slice`, ...).
pub(crate) fn this_typed_for(cx: &mut Cx, this: &Handle, method: &str) -> Result<(Elem, usize), Throw> {
    if let Some(info) = cx.typed_array_info(this) {
        return Ok(info);
    }
    let text = message_text(cx, this)?;
    Err(cx.type_error(&format!("Method %TypedArray%.prototype.{method} called on incompatible receiver {text}")))
}

/// A relative index (`slice`'s and `fill`'s `start` / `end`) clamped into `0..=len`; `default`
/// when it is undefined.
pub(crate) fn relative(cx: &mut Cx, v: &Handle, len: usize, default: usize) -> Result<usize, Throw> {
    if v.is_undefined() {
        return Ok(default);
    }
    let n = cx.to_integer_or_infinity(v)?;
    Ok(if n < 0.0 { (len as f64 + n).max(0.0) as usize } else { n.min(len as f64) as usize })
}

/// `set(source, offset = 0)`: copies the elements of an array-like into the array from `offset`.
pub fn set(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let (_, len) = this_typed(cx, this)?;
    let offset = cx.to_integer_or_infinity(args.get(1))?;
    if offset < 0.0 {
        return Err(cx.range_error("offset is out of bounds"));
    }
    let source = args.get(0);
    let n = cx.length_of_array_like(source)?;
    if offset + n as f64 > len as f64 {
        return Err(cx.range_error("offset is out of bounds"));
    }
    // An array's or a typed array's elements at once (a view of the same bytes read first): any
    // typed array of the same content type.
    if cx.set_from(this, offset as usize, source) {
        return Ok(Handle::undefined());
    }
    set_slow(cx, this, offset as u64, source, n)
}

/// `set`'s other sources (out of line: the fast path above stays lean): a typed array of the other
/// content type is the TypeError (SetTypedArrayFromTypedArray); an array of numbers is written at
/// once (its elements run no code); anything else element by element, each read, then written
/// (SetTypedArrayFromArrayLike: a getter sees the elements written before it, and an error stops
/// the writing there).
#[inline(never)]
fn set_slow(cx: &mut Cx, this: &Handle, offset: u64, source: &Handle, n: u64) -> Result<Handle, Throw> {
    if let Some((elem, _)) = cx.typed_array_info(this) {
        same_content(cx, elem, source)?;
    }
    if let Some(values) = cx.array_numbers(source)
        && cx.store_numbers(this, offset as usize, &values)
    {
        return Ok(Handle::undefined());
    }
    for i in 0..n {
        let v = cx.get_index(source, i)?;
        cx.set_index(this, offset + i, &v)?;
    }
    Ok(Handle::undefined())
}

/// `subarray(begin, end)`: a new view of the same buffer.
pub fn subarray(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let (elem, len) = this_typed_for(cx, this, "subarray")?;
    let from = relative(cx, args.get(0), len, 0)?;
    let to = relative(cx, args.get(1), len, len)?.max(from);
    let buffer = cx.get(this, "buffer")?;
    let base = cx.get(this, "byteOffset")?.as_f64().unwrap_or(0.0) as usize;
    let offset = base + from * elem.size();
    let made = match species(cx, this, elem)? {
        Species::Elem(e) if e == elem => {
            return Ok(cx.typed_array(class_of(elem), elem, &buffer, offset, to - from).expect("a view inside the view it was taken from"));
        }
        // Another type's constructor checks the view as `new` does (its alignment, its bounds).
        Species::Elem(e) => {
            let ctor = cx.class_constructor(class_of(e));
            construct_result(cx, &ctor, &[buffer, Handle::integer(offset as i64), Handle::integer((to - from) as i64)], None)?
        }
        Species::Ctor(c) => construct_result(cx, &c, &[buffer, Handle::integer(offset as i64), Handle::integer((to - from) as i64)], None)?,
    };
    // TypedArraySpeciesCreate: the species' array is of the receiver's content type.
    same_content(cx, elem, &made)?;
    Ok(made)
}

/// `slice(start, end)`: a new typed array (TypedArraySpeciesCreate) with a copy of the elements:
/// their bytes when it is of the same type, their values otherwise.
pub fn slice(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let (elem, len) = this_typed_for(cx, this, "slice")?;
    let from = relative(cx, args.get(0), len, 0)?;
    let to = relative(cx, args.get(1), len, len)?.max(from);
    let out = species_create(cx, this, elem, to - from)?;
    let count = to - from;
    if count == 0 {
        return Ok(out);
    }
    if cx.typed_array_info(&out).is_some_and(|(e, _)| e == elem) {
        // The same type: the bytes, so that a NaN keeps its bits, one by one upwards (the
        // species may have made a view of the same bytes). Read where they are: no buffer is made
        // for either array. The conversions ran no code since `out` was made, and an array's
        // length never changes.
        let size = elem.size();
        let copied = cx.copy_typed_bytes(this, from * size, &out, 0, count * size);
        debug_assert!(copied, "the bytes are within both views");
        return Ok(out);
    }
    for i in from..to {
        let v = cx.get_index(this, i as u64)?;
        cx.set_index(&out, (i - from) as u64, &v)?;
    }
    Ok(out)
}

/// What SpeciesConstructor(o, the default) gives for a typed array of `elem`: one of the realm's
/// typed array constructors (made directly), or another constructor.
pub(crate) enum Species {
    Elem(Elem),
    Ctor(Handle),
}

/// SpeciesConstructor(o, %elem's constructor%): `o.constructor[Symbol.species]`, the default
/// when either is undefined (or the species null); a TypeError when `constructor` is no object
/// or the species no constructor.
pub(crate) fn species(cx: &mut Cx, o: &Handle, elem: Elem) -> Result<Species, Throw> {
    let Some(s) = crate::species_constructor(cx, o)? else { return Ok(Species::Elem(elem)) };
    for (e, f) in CONSTRUCTORS {
        if cx.is_native(&s, f) {
            return Ok(Species::Elem(e));
        }
    }
    Ok(Species::Ctor(s))
}

/// TypedArraySpeciesCreate(o, « len »): a new typed array of `len` elements made by `o`'s
/// species constructor.
pub(crate) fn species_create(cx: &mut Cx, o: &Handle, elem: Elem, len: usize) -> Result<Handle, Throw> {
    let made = match species(cx, o, elem)? {
        Species::Elem(e) => fresh(cx, e, len)?,
        Species::Ctor(c) => construct_result(cx, &c, &[Handle::integer(len as i64)], Some(len))?,
    };
    // Of the receiver's content type, or the TypeError.
    same_content(cx, elem, &made)?;
    Ok(made)
}

/// TypedArrayCreateFromConstructor: `new c(...args)`, which must be a typed array, at least
/// `len` long when the argument was a length.
fn construct_result(cx: &mut Cx, c: &Handle, args: &[Handle], len: Option<usize>) -> Result<Handle, Throw> {
    let t = cx.construct(c, args, c)?;
    match cx.typed_array_info(&t) {
        None => Err(cx.type_error("this is not a typed array.")),
        Some((_, n)) if len.is_some_and(|len| n < len) => Err(cx.type_error("Derived TypedArray constructor created an array which was too small")),
        Some(_) => Ok(t),
    }
}

/// `fill(value, start, end)`: the value, converted once (ToNumber, or ToBigInt for the BigInts'
/// types), in every element of the range.
pub fn fill(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let (elem, len) = this_typed(cx, this)?;
    let v = to_element(cx, elem, args.get(0))?;
    let from = relative(cx, args.get(1), len, 0)?;
    let to = relative(cx, args.get(2), len, len)?;
    for i in from..to {
        cx.set_index(this, i as u64, &v)?;
    }
    Ok(this.clone())
}
