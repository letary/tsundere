//! tsundere-builtins: the builtins, safe Rust functions written against the VM's native contract
//! (`tsundere_core::native`) and nothing else, one file per object, each with the table that registers
//! it. How to write one: `README.md` in this crate.
//!
//! Internal to `tsundere-vm`, the tsundere engine's library: published only because it needs
//! this crate. No stability: anything here may change in any release. Use `tsundere-vm`.
//! Nightly Rust only: `nightly-2026-11-18`.
//!
//! The crate boundary is the contract: `tsundere_core::native` is all a builtin can reach, and
//! `#![forbid(unsafe_code)]` keeps it from reaching around it.
//!
//! `REALM` is what an embedder passes to `tsundere_core::Vm::new`, and its global names are what it
//! gives the compiler (`Realm::global_names`). The VM makes the objects from the tables.

// The contract is the whole point: a builtin that needed `unsafe` would be bypassing it.
#![forbid(unsafe_code)]

pub mod array;
mod bigint;
mod array_build;
mod array_search;
mod array_sort;
pub mod async_generator;
pub mod async_iterator;
pub mod boolean;
pub mod buffer;
mod collection;
pub mod console;
pub mod date;
mod date_parse;
mod date_time;
pub mod error;
pub mod function;
mod fdlibm;
pub mod global;
mod inspect;
pub mod iterator;
mod iterator_helpers;
pub mod json;
mod json_parse;
pub mod map;
pub mod math;
pub mod object;
mod object_define;
pub mod number;
mod number_format;
pub mod generator;
pub mod promise;
pub mod proxy;
pub mod reflect;
pub mod set;
mod set_ops;
pub mod string;
pub mod string_edit;
mod string_normalize;
pub mod symbol;
pub mod typedarray;
mod uri;
mod typedarray_order;
pub mod weak;
pub mod weakref;
mod wrapper;
pub mod regexp;
mod regexp_engine;
mod regexp_symbols;
mod string_regexp;

use tsundere_core::native::{Cx, Global, Handle, Intrinsic, Realm, Throw};

/// The global bindings, in the order of the module slots the compiler resolves their names to.
const GLOBALS: &[Global] = &[
    Global::Function("print", global::print, 0),
    Global::Function("now", global::now, 0),
    Global::Function("gc", global::gc, 0),
    Global::Object("Math", &math::MATH),
    Global::Class(&array::ARRAY),
    Global::Class(&object::OBJECT),
    Global::Class(&function::FUNCTION),
    Global::Object("JSON", &json::JSON),
    Global::Class(&error::ERROR),
    Global::Class(&error::TYPE_ERROR),
    Global::Class(&error::RANGE_ERROR),
    Global::Class(&error::REFERENCE_ERROR),
    Global::Class(&error::SYNTAX_ERROR),
    Global::Number("NaN", f64::NAN),
    Global::Number("Infinity", f64::INFINITY),
    Global::Class(&string::STRING),
    Global::Class(&number::NUMBER),
    Global::Class(&boolean::BOOLEAN),
    Global::Function("parseInt", global::parse_int, 2),
    Global::Function("parseFloat", global::parse_float, 1),
    Global::Function("isNaN", global::is_nan, 1),
    Global::Function("isFinite", global::is_finite, 1),
    Global::Object("console", &console::CONSOLE),
    Global::Class(&symbol::SYMBOL),
    Global::Class(&bigint::BIGINT),
    Global::Class(&promise::PROMISE),
    Global::Class(&proxy::PROXY),
    Global::Class(&weakref::WEAK_REF),
    Global::Class(&typedarray::ARRAY_BUFFER),
    Global::Hidden("%TypedArray%", &typedarray::TYPED_ARRAY),
    Global::Class(&typedarray::INT8_ARRAY),
    Global::Class(&typedarray::UINT8_ARRAY),
    Global::Class(&typedarray::UINT8_CLAMPED_ARRAY),
    Global::Class(&typedarray::INT16_ARRAY),
    Global::Class(&typedarray::UINT16_ARRAY),
    Global::Class(&typedarray::INT32_ARRAY),
    Global::Class(&typedarray::UINT32_ARRAY),
    Global::Class(&typedarray::FLOAT32_ARRAY),
    Global::Class(&typedarray::FLOAT64_ARRAY),
    Global::Class(&map::MAP),
    Global::Class(&set::SET),
    Global::Class(&weak::WEAK_MAP),
    Global::Class(&weak::WEAK_SET),
    Global::Class(&date::DATE),
    Global::This("globalThis"),
    Global::Class(&regexp::REGEXP),
    Global::Object("Reflect", &reflect::REFLECT),
    Global::Class(&buffer::DATA_VIEW),
    Global::Class(&iterator::ITERATOR),
    Global::Class(&error::EVAL_ERROR),
    Global::Class(&error::URI_ERROR),
    Global::Class(&error::AGGREGATE_ERROR),
    Global::Function("encodeURI", uri::encode_uri, 1),
    Global::Function("encodeURIComponent", uri::encode_uri_component, 1),
    Global::Function("decodeURI", uri::decode_uri, 1),
    Global::Function("decodeURIComponent", uri::decode_uri_component, 1),
    Global::Function("eval", global::eval, 1),
    Global::Class(&typedarray::BIGINT64_ARRAY),
    Global::Class(&typedarray::BIGUINT64_ARRAY),
];

/// Everything a program starts with: the globals, `Function.prototype`'s methods (the VM makes it
/// a function), and the prototypes of the iterators, of generators and async generators and
/// the functions that make them, of async functions and of the typed arrays
/// (%TypedArray%.prototype), which no constructor has (%IteratorPrototype% and
/// %AsyncIteratorPrototype% before those that inherit from them; the `Iterator` class takes
/// %IteratorPrototype% as its prototype). Every other builtin prototype is carried by its
/// class (`Array`, `Map`, ...).
pub static REALM: Realm = Realm {
    globals: GLOBALS,
    math: math::KERNELS,
    prototypes: &[
        (Intrinsic::FunctionPrototype, &function::PROTOTYPE),
        (Intrinsic::IteratorPrototype, &iterator::ITERATOR_PROTOTYPE),
        (Intrinsic::ArrayIteratorPrototype, &iterator::ARRAY_ITERATOR_PROTOTYPE),
        (Intrinsic::StringIteratorPrototype, &iterator::STRING_ITERATOR_PROTOTYPE),
        (Intrinsic::GeneratorPrototype, &generator::PROTOTYPE),
        (Intrinsic::MapIteratorPrototype, &map::ITERATOR_PROTOTYPE),
        (Intrinsic::SetIteratorPrototype, &set::ITERATOR_PROTOTYPE),
        (Intrinsic::RegExpStringIteratorPrototype, &regexp_symbols::STRING_ITERATOR_PROTOTYPE),
        (Intrinsic::TypedArrayPrototype, &typedarray::TYPED_ARRAY_PROTOTYPE),
        (Intrinsic::GeneratorFunctionPrototype, &generator::FUNCTION_PROTOTYPE),
        (Intrinsic::AsyncFunctionPrototype, &promise::ASYNC_FUNCTION_PROTOTYPE),
        (Intrinsic::AsyncIteratorPrototype, &async_iterator::ASYNC_ITERATOR_PROTOTYPE),
        (Intrinsic::AsyncGeneratorPrototype, &async_generator::PROTOTYPE),
        (Intrinsic::AsyncGeneratorFunctionPrototype, &async_generator::FUNCTION_PROTOTYPE),
        (Intrinsic::AsyncFromSyncIteratorPrototype, &async_iterator::ASYNC_FROM_SYNC_ITERATOR_PROTOTYPE),
        (Intrinsic::IteratorHelperPrototype, &iterator_helpers::HELPER_PROTOTYPE),
        (Intrinsic::WrapForValidIteratorPrototype, &iterator::WRAP_PROTOTYPE),
    ],
    async_start: Some(promise::async_start),
    async_generator_start: Some(async_generator::start),
    async_from_sync: Some(async_iterator::from_sync),
};

// ---------------------------------------------------------------------------------------------
// Steps that many builtins start with

/// RequireObjectCoercible(this) with V8's message for `method` ("Array.prototype.map called on
/// null or undefined"). The value is returned as it is.
#[inline(always)]
pub(crate) fn coercible<'a>(cx: &mut Cx, this: &'a Handle, method: &str) -> Result<&'a Handle, Throw> {
    if this.is_nullish() {
        return Err(called_on_nullish(cx, method));
    }
    Ok(this)
}

/// ToObject(this) of an array method (ECMA-262 7.1.18), for an object and a primitive alike.
/// `read`: what the elements are read from and written to: the object itself; a number's or a
/// boolean's wrapper, made here (`wrapper::wrap`: its indices are its prototype's); a string
/// itself (its units are what its wrapper has, whose index properties are not made yet).
/// `object`: what a callback is given as the object, the wrapper of a string too. Undefined and
/// null are V8's TypeError, "`method` called on null or undefined" (ToObject's text without a
/// `method`).
pub(crate) struct ThisObject<'a> {
    this: &'a Handle,
    boxed: Option<Handle>,
}

impl ThisObject<'_> {
    #[inline(always)]
    pub(crate) fn read(&self) -> &Handle {
        match &self.boxed {
            Some(w) if !self.this.is_string() => w,
            _ => self.this,
        }
    }

    #[inline(always)]
    pub(crate) fn object(&self) -> &Handle {
        self.boxed.as_ref().unwrap_or(self.this)
    }
}

#[inline(always)]
pub(crate) fn this_object<'a>(cx: &mut Cx, this: &'a Handle, method: &str) -> Result<ThisObject<'a>, Throw> {
    if this.is_object() {
        return Ok(ThisObject { this, boxed: None });
    }
    if this.is_nullish() {
        return Err(if method.is_empty() { cx.type_error("Cannot convert undefined or null to object") } else { called_on_nullish(cx, method) });
    }
    Ok(ThisObject { this, boxed: wrapper::wrap(cx, this) })
}

// The message is formatted out of line, so that the check costs the hot path one test.
#[cold]
#[inline(never)]
fn called_on_nullish(cx: &mut Cx, method: &str) -> Throw {
    cx.type_error(&format!("{method} called on null or undefined"))
}

/// ToObject(this), with the message V8 gives for the methods that convert without naming
/// themselves. There are no wrapper objects yet, so a primitive is returned as it is: what the
/// builtins here read of it (`length`, indices) is what its wrapper would give.
/// GetPrototypeFromConstructor for a constructor that makes its object with the class's own
/// prototype (an array, a buffer, a typed array: kinds of their own, which `Cx::new_instance`
/// does not make): when a subclass is being constructed (`class Stack extends Array`), the object
/// takes the subclass's `prototype`. Nothing to do when the class itself was named, which is
/// the usual `new`.
pub(crate) fn for_new_target(cx: &mut Cx, class: &'static tsundere_core::native::Class, o: Handle) -> Result<Handle, Throw> {
    if !cx.is_construct() {
        return Ok(o);
    }
    let nt = cx.new_target();
    if cx.is_native(&nt, class.constructor) {
        return Ok(o);
    }
    let proto = cx.get(&nt, tsundere_core::native::Name::PROTOTYPE)?;
    if proto.is_object() {
        cx.set_prototype_of(&o, &proto, true)?;
    }
    Ok(o)
}

#[inline(always)]
pub(crate) fn to_object<'a>(cx: &mut Cx, this: &'a Handle) -> Result<&'a Handle, Throw> {
    if this.is_nullish() {
        return Err(cx.type_error("Cannot convert undefined or null to object"));
    }
    Ok(this)
}

/// A relative index into something of length `len` (slice's start and end): ToIntegerOrInfinity
/// of `v`, from the end when negative, clamped to `0..=len`.
pub(crate) fn relative_index(cx: &mut Cx, v: &Handle, len: u64) -> Result<u64, Throw> {
    let rel = cx.to_integer_or_infinity(v)?;
    Ok(if rel < 0.0 { (len as f64 + rel).max(0.0) as u64 } else { rel.min(len as f64) as u64 })
}

/// `get [Symbol.species]` of `Array`, `Map`, `Set`, `RegExp`, `ArrayBuffer` and %TypedArray%:
/// `this`. (What their methods make is their own kind: none of them asks for it.)
pub(crate) fn species(_cx: &mut Cx, this: &Handle, _args: tsundere_core::native::Args) -> Result<Handle, Throw> {
    Ok(this.clone())
}

/// SpeciesConstructor(o, default): `o.constructor[Symbol.species]`, `None` for the default (the
/// constructor undefined, or the species undefined or null); a TypeError when `constructor` is
/// no object or the species no constructor.
pub(crate) fn species_constructor(cx: &mut Cx, o: &Handle) -> Result<Option<Handle>, Throw> {
    let c = cx.get(o, "constructor")?;
    if c.is_undefined() {
        return Ok(None);
    }
    if !c.is_object() {
        return Err(cx.type_error("object.constructor is not an object"));
    }
    let s = cx.get_key(&c, &Handle::well_known(tsundere_core::native::WellKnown::Species))?;
    if s.is_nullish() {
        return Ok(None);
    }
    if !cx.is_constructor(&s) {
        return Err(cx.type_error("object.constructor[Symbol.species] is not a constructor"));
    }
    Ok(Some(s))
}

/// The callback argument of an array method: a TypeError unless it is callable, with V8's
/// message ("number 5 is not a function", "object is not a function": `Cx::describe`).
pub(crate) fn callback<'a>(cx: &mut Cx, f: &'a Handle) -> Result<&'a Handle, Throw> {
    if f.is_callable() {
        return Ok(f);
    }
    let what = cx.describe(f);
    Err(cx.type_error(&format!("{what} is not a function")))
}

/// A value as V8 shows it inside a message without calling into JS (its NoSideEffectsToString):
/// a primitive's text (a symbol's `Symbol(description)`), `[object Array]` for an array and
/// `[object Float32Array]` for a typed array, an error's `name: message`, `#<A>` for another
/// object whose constructor is named `A` (`#<Map>`, `#<Object>`: `Cx::object_tag`). ("The
/// comparison function must be ...: 5", "Invalid index : 2.5".)
pub(crate) fn message_text(cx: &mut Cx, v: &Handle) -> Result<String, Throw> {
    if v.is_array() {
        return Ok("[object Array]".to_string());
    }
    if let Some((elem, _)) = cx.typed_array_info(v) {
        return Ok(format!("[object {}]", elem.name()));
    }
    if v.is_object() && !v.is_callable() && !v.is_error() {
        return Ok(cx.object_tag(v));
    }
    if v.is_symbol() {
        let s = cx.symbol_string(v);
        return cx.to_rust_string(&s);
    }
    // A primitive, a function (its fixed text) and an error convert without running JS.
    cx.to_rust_string(v)
}
