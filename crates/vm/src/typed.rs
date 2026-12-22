//! Typed native functions: a host function declared with Rust types ([`TypedFn`]), its arguments
//! converted by each parameter's type ([`Param`]) and its result made by its type ([`IntoJs`]),
//! with the signature kept as data on the function ([`Signature`]). The rules each type converts
//! by are the crate's contract ("Typed functions" in its documentation); they are written once,
//! here, and are what compiled code will do inline when it calls such a function directly.
//!
//! How a call goes (`TypedFn::invoke`, one body per arity, monomorphised for the closure): the
//! count of arguments against the required one, then every parameter *held* in order (the
//! conversions, which may run JS: an object's `valueOf`, a getter of a typed field; what one
//! throws is thrown on), then every one *lent* (the views of typed arrays borrowed by buffer,
//! from here on no JS may run), the closure called, the views given back, its result made into a
//! value (a `make` may run JS). A result that may borrow what was lent (`IntoJs::BORROWS`: text,
//! a host's own error type) is made before the views are given back instead. A function of
//! numbers, booleans and views also has a fast entry (`fast_entry`, `TypedFn::quick`): the same
//! call for arguments that convert with nothing run, its views lent by the same rules
//! (`QuickLent`), the ordinary call for any other. A function of numbers and booleans alone has
//! no `invoke` of its own: its ordinary call is one body for all of them (`call_plain`), which
//! converts the arguments by the signature and makes the quick call on what they became.
//!
//! The traits are public for their bounds; what they are made of is hidden: a type outside this
//! crate takes part through [`Struct`](crate::Struct) and [`host_type!`](crate::host_type).

use core::ffi::{CStr, c_void};
use core::cell::Cell;
use core::marker::PhantomData;
use std::borrow::Cow;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use tsundere_core::host::{FastCall, Finalizer, HostCall, HostFn, Signature, TypeDesc, TypeKind};
use tsundere_core::native::{Cx, Handle, Throw as Pending};

use crate::engine::{Inner, LEAF, LENT, bar, barred, finalize, finish, panicked, unbar};
use crate::value::{Lending, Quick, View};
use crate::{Class, Context, Error, ErrorKind, Exception, Persistent, Type, TypedArrayKind, Value};

// ---------------------------------------------------------------------------------------------
// A call, and what a parameter refuses

/// A call of a typed function as its parameters read it.
#[doc(hidden)]
pub struct Call<'c, 'e> {
    pub(crate) ctx: &'c Context<'e>,
    pub(crate) this: &'c Value<'e>,
    pub(crate) args: &'c [Value<'e>],
    pub(crate) name: &'c str,
    /// The function promised not to enter the engine (`FunctionOptions::leaf`).
    pub(crate) leaf: bool,
    /// Too few arguments answer the result's empty value (`Missing::Empty`).
    pub(crate) empty: bool,
}

/// Why a parameter refused its argument.
#[doc(hidden)]
pub enum Bad<'e> {
    /// What a conversion threw (an object's `valueOf`, a getter): thrown on as it is.
    Threw(Value<'e>),
    /// Not what the parameter takes: "a number", "a Float32Array".
    Not(&'static str),
    /// Not an instance of the struct or the host type named.
    NotA(&'static str),
    /// A view of a buffer another view of this call borrows, one of them mutably.
    Shared,
    /// A view whose elements are not aligned for the host's type (an external buffer's).
    Unaligned,
}

/// The place `this` is at, for the messages.
pub(crate) const THIS_PLACE: usize = usize::MAX;

/// What a missing argument reads as: undefined (only an optional parameter ever reads it).
const UNDEFINED: &Value<'static> = &Value::undefined();

/// A value as a message names it: its type, an array's or a typed array's kind.
pub(crate) fn kind_word(v: &Value<'_>) -> Cow<'static, str> {
    Cow::Borrowed(match v.type_of() {
        Type::Undefined => "undefined",
        Type::Null => "null",
        Type::Boolean => "a boolean",
        Type::Number => "a number",
        Type::String => "a string",
        Type::Symbol => "a symbol",
        Type::BigInt => "a BigInt",
        Type::Function => "a function",
        Type::Object if v.is_array() => "an array",
        Type::Object => match v.typed_array_kind() {
            // `an Int8Array`, `a Uint8Array`, `a Float32Array`, `a BigInt64Array`.
            Some(kind) => {
                let name = format!("{kind:?}Array");
                let an = if name.starts_with('I') { "an" } else { "a" };
                return Cow::Owned(format!("{an} {name}"));
            }
            None if crate::shared::array_buffer_data(v.handle()).is_some() => "an ArrayBuffer",
            None => "an object",
        },
    })
}

/// The TypeError of an argument a parameter refused, naming the function and the argument (or
/// the value a conversion threw).
#[cold]
#[inline(never)]
fn refuse<'e>(call: &Call<'_, 'e>, place: usize, v: &Value<'e>, bad: Bad<'e>) -> Value<'e> {
    let at = if place == THIS_PLACE { "this".to_string() } else { format!("argument {}", place + 1) };
    let name = call.name;
    let message = match bad {
        Bad::Threw(e) => return e,
        Bad::Not(what) => format!("{name}: {at} is {}, not {what}", kind_word(v)),
        Bad::NotA(what) => format!("{name}: {at} is {}, not a {what}", kind_word(v)),
        Bad::Shared => format!("{name}: {at} views a buffer another argument views, and one of the two is written"),
        Bad::Unaligned => format!("{name}: the elements of {at} are not aligned in memory for the host's type"),
    };
    call.ctx.error(ErrorKind::Type, &message)
}

/// The answer to a call with fewer arguments than the function requires.
#[cold]
#[inline(never)]
fn missing<'e>(call: &Call<'_, 'e>, required: usize, empty: Empty) -> Result<Value<'e>, Value<'e>> {
    if call.empty {
        return Ok(empty_value(call.ctx, empty));
    }
    let s = if required == 1 { "" } else { "s" };
    let message = format!("{}: {required} argument{s} required, {} passed", call.name, call.args.len());
    Err(call.ctx.error(ErrorKind::Type, &message))
}

/// A result made with the lifetime the closure's arguments were lent for, as the engine's value
/// it is (a value's lifetime is its engine's; the call's is only shorter).
#[inline(always)]
fn rebind<'x, 'y>(r: Result<Value<'x>, Value<'x>>) -> Result<Value<'y>, Value<'y>> {
    match r {
        Ok(v) => Ok(Value::new(v.into_handle())),
        Err(e) => Err(Value::new(e.into_handle())),
    }
}

/// The engine barred while a leaf function runs (`FunctionOptions::leaf`).
struct LeafBar(bool);

impl LeafBar {
    #[inline(always)]
    fn new(on: bool) -> LeafBar {
        if on {
            bar(LEAF);
        }
        LeafBar(on)
    }
}

impl Drop for LeafBar {
    #[inline(always)]
    fn drop(&mut self) {
        if self.0 {
            unbar(LEAF);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The conversions: the contract's rules, once

/// What a conversion that entered the engine threw, as a refusal.
#[inline]
fn converted<'e, T>(ctx: &Context<'e>, js: bool, f: impl FnOnce(&mut Cx) -> Result<T, Pending>) -> Result<T, Bad<'e>> {
    ctx.enter(js, |cx| f(cx).map_err(|t| cx.catch(t))).map_err(|h| Bad::Threw(Value::new(h)))
}

/// A number parameter's rule: a number as it is; a symbol or a BigInt refused (ToNumber would
/// throw a TypeError naming neither the function nor the argument); anything else ToNumber, an
/// object through its `valueOf` (JS runs, and what it throws is thrown on).
#[inline(always)]
pub(crate) fn number<'e>(ctx: &Context<'e>, v: &Value<'e>) -> Result<f64, Bad<'e>> {
    match v.as_number() {
        Some(x) => Ok(x),
        None => number_slow(ctx, v),
    }
}

#[cold]
#[inline(never)]
fn number_slow<'e>(ctx: &Context<'e>, v: &Value<'e>) -> Result<f64, Bad<'e>> {
    let h = v.handle();
    if h.is_symbol() || h.is_bigint() {
        return Err(Bad::Not("a number"));
    }
    converted(ctx, h.is_object(), |cx| cx.to_number(h))
}

/// ToInt32 of a parameter: an int32 as it is, any other number reduced modulo 2^32 (NaN and the
/// infinities 0). The narrower integers are this, cut to their width (ToUint8 and the others).
#[inline(always)]
fn int32<'e>(ctx: &Context<'e>, v: &Value<'e>) -> Result<i32, Bad<'e>> {
    match v.handle().as_i32() {
        Some(i) => Ok(i),
        None => Ok(tsundere_core::number::to_int32(number(ctx, v)?)),
    }
}

/// A string parameter's rule: a string's text; a symbol refused; anything else ToString (an
/// object through its `toString`: JS runs).
pub(crate) fn text<'e>(ctx: &Context<'e>, v: &Value<'e>) -> Result<String, Bad<'e>> {
    if let Some(s) = v.with_str(str::to_owned) {
        return Ok(s);
    }
    if v.handle().is_symbol() {
        return Err(Bad::Not("a string"));
    }
    converted(ctx, v.is_object(), |cx| cx.to_rust_string(v.handle()))
}

// ---------------------------------------------------------------------------------------------
// Parameters

/// A type a typed function's parameter can have: the conversion of an argument into it, by the
/// rule of the crate's table ("Typed functions"). Implemented here for the numbers, `bool`,
/// text, values, views of typed arrays, `Option`, callbacks, the context and `this`, a
/// [`Struct`](crate::Struct), and a host type declared with [`host_type!`](crate::host_type).
pub trait Param {
    /// The parameter as the closure gets it, for the call (`&'a str`, `&'a [f32]`, `u32`).
    #[doc(hidden)]
    type Item<'a>;
    /// What the argument is converted into before anything is lent.
    #[doc(hidden)]
    type Hold<'e>;
    /// The parameter as compiled code passes it, or `NoRaw`.
    #[doc(hidden)]
    type Raw: Copy;
    /// Its type in the function's signature.
    #[doc(hidden)]
    const TYPE: TypeDesc;
    /// Whether it has a raw form (a number or a boolean).
    #[doc(hidden)]
    const RAW: bool;
    /// Whether its `lend` lends a view of a buffer (the call's `Lending` gives it back).
    #[doc(hidden)]
    const LENDS: bool = false;
    /// Converts the argument `v` (undefined when it is missing); `at` is its place (where the
    /// rest begins, for `Rest`).
    #[doc(hidden)]
    fn hold<'e>(call: &Call<'_, 'e>, v: &Value<'e>, at: usize) -> Result<Self::Hold<'e>, Bad<'e>>;
    /// Lends what was held for the call.
    #[doc(hidden)]
    fn lend<'a, 'e: 'a>(hold: &'a mut Self::Hold<'e>, call: &'a Call<'a, 'e>) -> Result<Self::Item<'a>, Bad<'e>>;
    /// The parameter of its raw form.
    #[doc(hidden)]
    fn from_raw(raw: Self::Raw) -> Self::Item<'static>;
    /// Whether `quick` takes some arguments: a function all of whose parameters do has a fast
    /// entry (`HostFn::fast`).
    #[doc(hidden)]
    const QUICK: bool = false;
    /// `hold` of an argument that converts with nothing run and nothing refused (a number for a
    /// number's parameter, any value for a boolean's, nothing for the context, a typed array of a
    /// view's element type, null or undefined for an `Option`), by `hold`'s own rule; `None` for
    /// any other, which only the ordinary call converts (`fast_entry` then makes that call).
    #[doc(hidden)]
    #[inline(always)]
    fn quick<'e>(call: &Call<'_, 'e>, v: &Value<'e>) -> Option<Self::Hold<'e>> {
        let _ = (call, v);
        None
    }
    /// `lend` of what `quick` held, for the fast entry: a view's slice with nothing recorded of
    /// its own (the call's `QuickLent` lends its views together); anything else's `lend`, which
    /// refuses nothing of a `QUICK` parameter.
    #[doc(hidden)]
    #[inline(always)]
    fn quick_lend<'a, 'e: 'a>(hold: &'a mut Self::Hold<'e>, call: &'a Call<'a, 'e>) -> Option<Self::Item<'a>> {
        Self::lend(hold, call).ok()
    }
    /// How many views what `quick` held lends: one for a view, none for anything else.
    #[doc(hidden)]
    #[inline(always)]
    fn quick_views(hold: &Self::Hold<'_>) -> u64 {
        let _ = hold;
        0
    }
    /// The view `quick` held of the argument `v`, as `View::push` records it: its buffer's bytes
    /// and whether it is written; no bytes for anything else.
    #[doc(hidden)]
    #[inline(always)]
    fn quick_span(hold: &Self::Hold<'_>, v: &Value<'_>) -> (usize, usize, bool) {
        let _ = (hold, v);
        (0, 0, false)
    }
}

/// The raw form of a type that has none: no value.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub enum NoRaw {}

/// Where parameter `P` reads from: `this`, the next argument (undefined when the call passed
/// fewer), or nothing (the context, the rest).
#[inline(always)]
fn source<'c, 'e, P: Param>(call: &Call<'c, 'e>, at: &mut usize) -> (&'c Value<'e>, usize) {
    let t = P::TYPE;
    if t.flags & TypeDesc::THIS != 0 {
        (call.this, THIS_PLACE)
    } else if matches!(t.kind, TypeKind::Context | TypeKind::Rest) {
        (UNDEFINED, *at)
    } else {
        let i = *at;
        *at += 1;
        (call.args.get(i).unwrap_or(UNDEFINED), i)
    }
}

/// Whether a parameter of type `t` takes an argument.
pub(crate) const fn is_arg(t: TypeDesc) -> bool {
    !matches!(t.kind, TypeKind::Context | TypeKind::Rest) && t.flags & TypeDesc::THIS == 0
}

/// The arguments a function of these parameters requires: up to its last one that is not
/// optional.
const fn required(params: &[TypeDesc]) -> u8 {
    let (mut i, mut args, mut required) = (0, 0, 0);
    while i < params.len() {
        let t = params[i];
        if is_arg(t) {
            args += 1;
            if t.flags & TypeDesc::OPTIONAL == 0 {
                required = args;
            }
        }
        i += 1;
    }
    required
}

/// A parameter that converts into a value of its own, which the closure gets as it is.
macro_rules! owned_param {
    ($t:ty, $desc:expr, |$ctx:ident, $v:ident| $conv:expr) => {
        impl Param for $t {
            type Item<'a> = $t;
            type Hold<'e> = Option<$t>;
            type Raw = NoRaw;
            const TYPE: TypeDesc = $desc;
            const RAW: bool = false;
            #[inline(always)]
            fn hold<'e>(call: &Call<'_, 'e>, $v: &Value<'e>, _: usize) -> Result<Option<$t>, Bad<'e>> {
                let $ctx = call.ctx;
                $conv.map(Some)
            }
            #[inline(always)]
            fn lend<'a, 'e: 'a>(hold: &'a mut Option<$t>, _: &'a Call<'a, 'e>) -> Result<$t, Bad<'e>> {
                Ok(hold.take().expect("a parameter lent once"))
            }
            fn from_raw(raw: NoRaw) -> $t {
                match raw {}
            }
        }

        impl<'e> FromJs<'e> for $t {
            fn from_js($ctx: &Context<'e>, $v: &Value<'e>) -> Result<$t, Bad<'e>> {
                $conv
            }
        }
    };
}

/// A number or a boolean: its raw form is itself; `$quick` is `hold`'s rule for an argument it
/// converts with nothing run (`Param::quick`).
macro_rules! scalar_param {
    ($t:ty, $kind:ident, |$ctx:ident, $v:ident| $conv:expr, |$q:ident| $quick:expr) => {
        impl Param for $t {
            type Item<'a> = $t;
            type Hold<'e> = $t;
            type Raw = $t;
            const TYPE: TypeDesc = TypeDesc::of(TypeKind::$kind);
            const RAW: bool = true;
            #[inline(always)]
            fn hold<'e>(call: &Call<'_, 'e>, $v: &Value<'e>, _: usize) -> Result<$t, Bad<'e>> {
                let $ctx = call.ctx;
                $conv
            }
            #[inline(always)]
            fn lend<'a, 'e: 'a>(hold: &'a mut $t, _: &'a Call<'a, 'e>) -> Result<$t, Bad<'e>> {
                Ok(*hold)
            }
            #[inline(always)]
            fn from_raw(raw: $t) -> $t {
                raw
            }
            const QUICK: bool = true;
            #[inline(always)]
            fn quick<'e>(_: &Call<'_, 'e>, $q: &Value<'e>) -> Option<$t> {
                $quick
            }
        }

        impl<'e> FromJs<'e> for $t {
            #[inline(always)]
            fn from_js($ctx: &Context<'e>, $v: &Value<'e>) -> Result<$t, Bad<'e>> {
                $conv
            }
        }
    };
}

/// `int32`'s rule for a number (`Param::quick`): an int32 as it is, a double within `to_int32`'s
/// first case (below 2^63) truncated; `None` for anything else (no number, NaN, an infinity, a
/// double past it), which the ordinary call converts. Nothing here calls out (`trunc`, `fmod`).
#[inline(always)]
fn int32_quick(v: &Value<'_>) -> Option<i32> {
    let h = v.handle();
    if let Some(i) = h.as_int_held() {
        return Some(i);
    }
    let f = h.as_f64()?;
    (f.abs() < 9.0e18).then(|| f as i64 as i32)
}

scalar_param!(f64, F64, |ctx, v| number(ctx, v), |v| v.as_number());
scalar_param!(f32, F32, |ctx, v| number(ctx, v).map(|x| x as f32), |v| v.as_number().map(|x| x as f32));
scalar_param!(i32, I32, |ctx, v| int32(ctx, v), |v| int32_quick(v));
scalar_param!(u32, U32, |ctx, v| int32(ctx, v).map(|i| i as u32), |v| int32_quick(v).map(|i| i as u32));
scalar_param!(i16, I16, |ctx, v| int32(ctx, v).map(|i| i as i16), |v| int32_quick(v).map(|i| i as i16));
scalar_param!(u16, U16, |ctx, v| int32(ctx, v).map(|i| i as u16), |v| int32_quick(v).map(|i| i as u16));
scalar_param!(i8, I8, |ctx, v| int32(ctx, v).map(|i| i as i8), |v| int32_quick(v).map(|i| i as i8));
scalar_param!(u8, U8, |ctx, v| int32(ctx, v).map(|i| i as u8), |v| int32_quick(v).map(|i| i as u8));
// Rust's `as`: toward zero, saturating at the type's ends, NaN 0.
scalar_param!(i64, I64, |ctx, v| number(ctx, v).map(|x| x as i64), |v| v.as_number().map(|x| x as i64));
scalar_param!(u64, U64, |ctx, v| number(ctx, v).map(|x| x as u64), |v| v.as_number().map(|x| x as u64));
// ToBoolean runs nothing and refuses nothing: every value is taken.
scalar_param!(
    bool,
    Bool,
    |ctx, v| {
        let _ = ctx;
        Ok(v.to_bool())
    },
    |v| Some(v.to_bool())
);

owned_param!(String, TypeDesc::of(TypeKind::String), |ctx, v| text(ctx, v));
owned_param!(Persistent, TypeDesc::of(TypeKind::Persistent), |ctx, v| Ok(ctx.persist(v)));

/// The text of a string argument, lent for the call: where the string keeps it (ASCII), or
/// converted into a string of the host's.
#[doc(hidden)]
pub enum StrHold {
    Lent(*const u8, usize),
    Own(String),
}

impl Param for &str {
    type Item<'a> = &'a str;
    type Hold<'e> = StrHold;
    type Raw = NoRaw;
    const TYPE: TypeDesc = TypeDesc::of(TypeKind::Str);
    const RAW: bool = false;
    #[inline]
    fn hold<'e>(call: &Call<'_, 'e>, v: &Value<'e>, _: usize) -> Result<StrHold, Bad<'e>> {
        if let Some(units) = v.handle().as_units() {
            return Ok(match crate::value::ascii(units) {
                // The argument's string keeps the text: the caller's frame holds it for the call.
                Some(a) => StrHold::Lent(a.as_ptr(), a.len()),
                None => {
                    let mut own = String::new();
                    crate::value::utf8_into(units, &mut own);
                    StrHold::Own(own)
                }
            });
        }
        text(call.ctx, v).map(StrHold::Own)
    }
    #[inline]
    fn lend<'a, 'e: 'a>(hold: &'a mut StrHold, _: &'a Call<'a, 'e>) -> Result<&'a str, Bad<'e>> {
        Ok(match hold {
            // SAFETY: ASCII text of a string the caller's frame keeps alive for the call (strings
            // never change).
            StrHold::Lent(p, n) => unsafe { core::str::from_utf8_unchecked(core::slice::from_raw_parts(*p, *n)) },
            StrHold::Own(s) => s.as_str(),
        })
    }
    fn from_raw(raw: NoRaw) -> &'static str {
        match raw {}
    }
}

/// The text of an argument as a C string for the call: the text and a NUL, in a buffer of the
/// call's (in the hold itself up to `CStrHold::INLINE` bytes, the heap beyond). A NUL inside the
/// text ends it there for C.
#[doc(hidden)]
pub struct CStrHold {
    inline: [u8; CStrHold::INLINE],
    heap: Vec<u8>,
    len: usize,
}

impl CStrHold {
    const INLINE: usize = 128;

    fn of(text: &str) -> CStrHold {
        let bytes = text.as_bytes();
        let mut h = CStrHold { inline: [0; CStrHold::INLINE], heap: Vec::new(), len: bytes.len() };
        if bytes.len() < CStrHold::INLINE {
            h.inline[..bytes.len()].copy_from_slice(bytes);
        } else {
            h.heap.reserve_exact(bytes.len() + 1);
            h.heap.extend_from_slice(bytes);
            h.heap.push(0);
        }
        h
    }

    fn get(&self) -> &CStr {
        let with_nul = if self.len < CStrHold::INLINE { &self.inline[..self.len + 1] } else { &self.heap[..] };
        CStr::from_bytes_until_nul(with_nul).expect("a C string ends with a NUL")
    }
}

/// The text a C engine's `const char*` takes: the `&str` rule, the text copied with a NUL after it
/// (`TypeKind::Str`, `elem` 1).
impl Param for &CStr {
    type Item<'a> = &'a CStr;
    type Hold<'e> = CStrHold;
    type Raw = NoRaw;
    const TYPE: TypeDesc = TypeDesc { kind: TypeKind::Str, elem: 1, flags: 0 };
    const RAW: bool = false;
    #[inline]
    fn hold<'e>(call: &Call<'_, 'e>, v: &Value<'e>, at: usize) -> Result<CStrHold, Bad<'e>> {
        let text = <&str as Param>::hold(call, v, at)?;
        Ok(match &text {
            // SAFETY: as `&str`'s lend: the string is alive for the call.
            StrHold::Lent(p, n) => CStrHold::of(unsafe { core::str::from_utf8_unchecked(core::slice::from_raw_parts(*p, *n)) }),
            StrHold::Own(s) => CStrHold::of(s),
        })
    }
    #[inline]
    fn lend<'a, 'e: 'a>(hold: &'a mut CStrHold, _: &'a Call<'a, 'e>) -> Result<&'a CStr, Bad<'e>> {
        Ok(hold.get())
    }
    fn from_raw(raw: NoRaw) -> &'static CStr {
        match raw {}
    }
}

impl Param for Value<'_> {
    type Item<'a> = Value<'a>;
    type Hold<'e> = Value<'e>;
    type Raw = NoRaw;
    const TYPE: TypeDesc = TypeDesc::of(TypeKind::Value);
    const RAW: bool = false;
    #[inline(always)]
    fn hold<'e>(_: &Call<'_, 'e>, v: &Value<'e>, _: usize) -> Result<Value<'e>, Bad<'e>> {
        Ok(v.clone())
    }
    #[inline(always)]
    fn lend<'a, 'e: 'a>(hold: &'a mut Value<'e>, _: &'a Call<'a, 'e>) -> Result<Value<'a>, Bad<'e>> {
        Ok(core::mem::take(hold))
    }
    fn from_raw(raw: NoRaw) -> Value<'static> {
        match raw {}
    }
}

impl<'e2> FromJs<'e2> for Value<'e2> {
    #[inline(always)]
    fn from_js(_: &Context<'e2>, v: &Value<'e2>) -> Result<Value<'e2>, Bad<'e2>> {
        Ok(v.clone())
    }
}

impl Param for &Value<'_> {
    type Item<'a> = &'a Value<'a>;
    /// Its place: an argument's index, or `THIS_PLACE`.
    type Hold<'e> = usize;
    type Raw = NoRaw;
    const TYPE: TypeDesc = TypeDesc::of(TypeKind::Value);
    const RAW: bool = false;
    #[inline(always)]
    fn hold<'e>(_: &Call<'_, 'e>, _: &Value<'e>, at: usize) -> Result<usize, Bad<'e>> {
        Ok(at)
    }
    #[inline(always)]
    fn lend<'a, 'e: 'a>(hold: &'a mut usize, call: &'a Call<'a, 'e>) -> Result<&'a Value<'a>, Bad<'e>> {
        Ok(if *hold == THIS_PLACE { call.this } else { call.args.get(*hold).unwrap_or(UNDEFINED) })
    }
    fn from_raw(raw: NoRaw) -> &'static Value<'static> {
        match raw {}
    }
}

impl Param for &Context<'_> {
    type Item<'a> = &'a Context<'a>;
    type Hold<'e> = ();
    type Raw = NoRaw;
    const TYPE: TypeDesc = TypeDesc::of(TypeKind::Context);
    const RAW: bool = false;
    #[inline(always)]
    fn hold<'e>(_: &Call<'_, 'e>, _: &Value<'e>, _: usize) -> Result<(), Bad<'e>> {
        Ok(())
    }
    #[inline(always)]
    fn lend<'a, 'e: 'a>(_: &'a mut (), call: &'a Call<'a, 'e>) -> Result<&'a Context<'a>, Bad<'e>> {
        Ok(call.ctx)
    }
    fn from_raw(raw: NoRaw) -> &'static Context<'static> {
        match raw {}
    }
    const QUICK: bool = true;
    #[inline(always)]
    fn quick<'e>(_: &Call<'_, 'e>, _: &Value<'e>) -> Option<()> {
        Some(())
    }
}

impl<P: Param> Param for Option<P> {
    type Item<'a> = Option<P::Item<'a>>;
    type Hold<'e> = Option<P::Hold<'e>>;
    type Raw = NoRaw;
    const TYPE: TypeDesc = {
        let t = P::TYPE;
        assert!(is_arg(t), "an `Option` of a parameter that takes no argument");
        TypeDesc { flags: t.flags | TypeDesc::OPTIONAL, ..t }
    };
    const RAW: bool = false;
    const LENDS: bool = P::LENDS;
    #[inline(always)]
    fn hold<'e>(call: &Call<'_, 'e>, v: &Value<'e>, at: usize) -> Result<Self::Hold<'e>, Bad<'e>> {
        if v.is_undefined() || v.is_null() {
            return Ok(None);
        }
        P::hold(call, v, at).map(Some)
    }
    #[inline(always)]
    fn lend<'a, 'e: 'a>(hold: &'a mut Self::Hold<'e>, call: &'a Call<'a, 'e>) -> Result<Self::Item<'a>, Bad<'e>> {
        match hold {
            Some(h) => P::lend(h, call).map(Some),
            None => Ok(None),
        }
    }
    fn from_raw(raw: NoRaw) -> Self::Item<'static> {
        match raw {}
    }
    const QUICK: bool = P::QUICK;
    /// `hold`'s rule: null and undefined are `None`, anything else `P`'s quick conversion.
    #[inline(always)]
    fn quick<'e>(call: &Call<'_, 'e>, v: &Value<'e>) -> Option<Self::Hold<'e>> {
        if v.is_undefined() || v.is_null() {
            return Some(None);
        }
        P::quick(call, v).map(Some)
    }
    #[inline(always)]
    fn quick_lend<'a, 'e: 'a>(hold: &'a mut Self::Hold<'e>, call: &'a Call<'a, 'e>) -> Option<Self::Item<'a>> {
        match hold {
            Some(h) => P::quick_lend(h, call).map(Some),
            None => Some(None),
        }
    }
    #[inline(always)]
    fn quick_views(hold: &Self::Hold<'_>) -> u64 {
        hold.as_ref().map_or(0, P::quick_views)
    }
    #[inline(always)]
    fn quick_span(hold: &Self::Hold<'_>, v: &Value<'_>) -> (usize, usize, bool) {
        match hold {
            Some(h) => P::quick_span(h, v),
            None => (0, 0, false),
        }
    }
}

impl<'e2, T: FromJs<'e2>> FromJs<'e2> for Option<T> {
    fn from_js(ctx: &Context<'e2>, v: &Value<'e2>) -> Result<Option<T>, Bad<'e2>> {
        if v.is_undefined() || v.is_null() {
            return Ok(None);
        }
        T::from_js(ctx, v).map(Some)
    }
}

impl<'e2> FromJs<'e2> for () {
    /// Any value, ignored: a callback whose result does not matter.
    fn from_js(_: &Context<'e2>, _: &Value<'e2>) -> Result<(), Bad<'e2>> {
        Ok(())
    }
}

/// `this`, read by `P`'s rule: `|this: This<&Value>, ...|`, `|s: This<&Sprite>|`.
#[derive(Clone, Copy, Debug)]
pub struct This<P>(pub P);

impl<P> core::ops::Deref for This<P> {
    type Target = P;
    fn deref(&self) -> &P {
        &self.0
    }
}

impl<P: Param> Param for This<P> {
    type Item<'a> = This<P::Item<'a>>;
    type Hold<'e> = P::Hold<'e>;
    type Raw = NoRaw;
    const TYPE: TypeDesc = {
        let t = P::TYPE;
        assert!(is_arg(t), "`This` of a parameter that takes no argument");
        TypeDesc { flags: t.flags | TypeDesc::THIS, ..t }
    };
    const RAW: bool = false;
    const LENDS: bool = P::LENDS;
    #[inline(always)]
    fn hold<'e>(call: &Call<'_, 'e>, v: &Value<'e>, at: usize) -> Result<Self::Hold<'e>, Bad<'e>> {
        P::hold(call, v, at)
    }
    #[inline(always)]
    fn lend<'a, 'e: 'a>(hold: &'a mut Self::Hold<'e>, call: &'a Call<'a, 'e>) -> Result<Self::Item<'a>, Bad<'e>> {
        P::lend(hold, call).map(This)
    }
    fn from_raw(raw: NoRaw) -> Self::Item<'static> {
        match raw {}
    }
}

/// The arguments from this parameter's place on, as they are: a function of any number of them.
#[derive(Clone, Copy, Debug)]
pub struct Rest<'a>(pub &'a [Value<'a>]);

impl<'a> core::ops::Deref for Rest<'a> {
    type Target = [Value<'a>];
    fn deref(&self) -> &[Value<'a>] {
        self.0
    }
}

impl Param for Rest<'_> {
    type Item<'a> = Rest<'a>;
    type Hold<'e> = usize;
    type Raw = NoRaw;
    const TYPE: TypeDesc = TypeDesc::of(TypeKind::Rest);
    const RAW: bool = false;
    #[inline(always)]
    fn hold<'e>(_: &Call<'_, 'e>, _: &Value<'e>, at: usize) -> Result<usize, Bad<'e>> {
        Ok(at)
    }
    #[inline(always)]
    fn lend<'a, 'e: 'a>(hold: &'a mut usize, call: &'a Call<'a, 'e>) -> Result<Rest<'a>, Bad<'e>> {
        Ok(Rest(&call.args[(*hold).min(call.args.len())..]))
    }
    fn from_raw(raw: NoRaw) -> Rest<'static> {
        match raw {}
    }
}

// --- views of typed arrays

/// An element type of a typed array a view parameter (`&[T]`, `&mut [T]`) or a result of numbers
/// (`[T; N]`, `Vec<T>`) has: `f32` a `Float32Array`'s, `u8` a `Uint8Array`'s (or a
/// `Uint8ClampedArray`'s, or an `ArrayBuffer`'s bytes), and so on.
pub trait Elem: Copy + 'static {
    /// The kind of typed array of these elements.
    #[doc(hidden)]
    const KIND: TypedArrayKind;
    /// Another kind a view takes (`Uint8ClampedArray` for `u8`).
    #[doc(hidden)]
    const ALSO: Option<TypedArrayKind> = None;
    /// Whether a view takes an `ArrayBuffer`'s bytes.
    #[doc(hidden)]
    const BUFFER: bool = false;
    /// What a refusal says it takes.
    #[doc(hidden)]
    const WHAT: &'static str;
}

macro_rules! elem {
    ($t:ty, $kind:ident, $what:literal $(, $also:ident, $buffer:literal)?) => {
        impl Elem for $t {
            const KIND: TypedArrayKind = TypedArrayKind::$kind;
            $(const ALSO: Option<TypedArrayKind> = Some(TypedArrayKind::$also);
            const BUFFER: bool = $buffer;)?
            const WHAT: &'static str = $what;
        }
    };
}

elem!(i8, Int8, "an Int8Array");
elem!(u8, Uint8, "a Uint8Array (or a Uint8ClampedArray, an ArrayBuffer)", Uint8Clamped, true);
elem!(i16, Int16, "an Int16Array");
elem!(u16, Uint16, "a Uint16Array");
elem!(i32, Int32, "an Int32Array");
elem!(u32, Uint32, "a Uint32Array");
elem!(f32, Float32, "a Float32Array");
elem!(f64, Float64, "a Float64Array");
elem!(i64, BigInt64, "a BigInt64Array");
elem!(u64, BigUint64, "a BigUint64Array");

/// A view's argument before it is lent: its elements, and the bytes of its whole buffer (what
/// the borrow is by, which the call's `Lending` gives back).
#[doc(hidden)]
pub struct ViewHold {
    ptr: *mut u8,
    len: usize,
    start: usize,
    end: usize,
}

/// Reads a view's argument: a typed array of `T`'s kind (or what else `T` takes).
fn view_hold<'e, T: Elem>(v: &Value<'e>) -> Result<ViewHold, Bad<'e>> {
    let h = v.handle();
    let (ptr, bytes) = match crate::shared::typed_array_data(h) {
        Some((kind, p, bytes)) if kind == T::KIND || Some(kind) == T::ALSO => (p, bytes),
        None if T::BUFFER && crate::shared::array_buffer_data(h).is_some() => crate::shared::array_buffer_data(h).unwrap(),
        _ => return Err(Bad::Not(T::WHAT)),
    };
    let len = bytes / size_of::<T>();
    let ptr = if len == 0 { core::ptr::NonNull::<T>::dangling().as_ptr() as *mut u8 } else { ptr };
    if !(ptr as usize).is_multiple_of(align_of::<T>()) {
        return Err(Bad::Unaligned);
    }
    let (p, n) = tsundere_core::host::buffer_extent(h).unwrap_or((ptr, 0));
    Ok(ViewHold { ptr, len, start: p as usize, end: p as usize + n })
}

/// Borrows a view's buffer for the call (by buffer, as `Value::with_bytes` does), until the call's
/// `Lending` gives it back.
fn view_lend<'e>(hold: &mut ViewHold, mutable: bool) -> Result<(), Bad<'e>> {
    View::push(hold.start, hold.end, mutable).map_err(|_| Bad::Shared)
}

// The element types of `TypedArrayKind` are the core's (`Elem`), by the same numbers: a typed
// array's element byte is compared with `T::KIND` as it is (`view_quick`).
const _: () = {
    use tsundere_core::native::Elem as E;
    let pairs = [
        (TypedArrayKind::Int8, E::Int8),
        (TypedArrayKind::Uint8, E::Uint8),
        (TypedArrayKind::Uint8Clamped, E::Uint8Clamped),
        (TypedArrayKind::Int16, E::Int16),
        (TypedArrayKind::Uint16, E::Uint16),
        (TypedArrayKind::Int32, E::Int32),
        (TypedArrayKind::Uint32, E::Uint32),
        (TypedArrayKind::Float32, E::Float32),
        (TypedArrayKind::Float64, E::Float64),
        (TypedArrayKind::BigInt64, E::BigInt64),
        (TypedArrayKind::BigUint64, E::BigUint64),
    ];
    let mut i = 0;
    while i < pairs.len() {
        assert!(pairs[i].0 as u8 == pairs[i].1 as u8);
        i += 1;
    }
};

/// `view_hold` of an argument it takes with nothing refused (`Param::quick`): a typed array of
/// `T`'s kind (or what else `T` takes) whose elements are aligned for `T`; `None` for anything
/// else, which only the ordinary call reads (and refuses). The bytes of its buffer are not read
/// here: `view_span` finds them when two views could alias, `Quick` when a lending inside the
/// call asks.
#[inline(always)]
fn view_quick<T: Elem>(v: &Value<'_>) -> Option<ViewHold> {
    let h = v.handle();
    let also = match T::ALSO {
        Some(k) => k as u8,
        None => T::KIND as u8,
    };
    let (ptr, len) = match tsundere_core::host::typed_array_of(h, T::KIND as u8, also) {
        Some(x) => x,
        None if T::BUFFER => {
            let (p, bytes) = crate::shared::array_buffer_data(h)?;
            (p, bytes / size_of::<T>())
        }
        None => return None,
    };
    let ptr = if len == 0 { core::ptr::NonNull::<T>::dangling().as_ptr() as *mut u8 } else { ptr };
    if !(ptr as usize).is_multiple_of(align_of::<T>()) {
        return None;
    }
    Some(ViewHold { ptr, len, start: 0, end: 0 })
}

/// The bytes a view `view_quick` held borrows, as `view_hold`'s `start` and `end` (its buffer's,
/// all of them), and whether it is written: what `View::push` records.
#[inline(always)]
fn view_span(hold: &ViewHold, v: &Value<'_>, mutable: bool) -> (usize, usize, bool) {
    let (p, n) = tsundere_core::host::buffer_extent(v.handle()).unwrap_or((hold.ptr, 0));
    (p as usize, p as usize + n, mutable)
}

/// Whether two of a call's views alias, one of them written (`quick_span` of each parameter, no
/// bytes for one that lends nothing): what the ordinary call refuses (`Bad::Shared`). Each pair
/// once, unrolled: the pairs of what lends nothing fold away.
#[inline(always)]
fn views_clash<const N: usize>(spans: [(usize, usize, bool); N]) -> bool {
    let mut i = 1;
    while i < N {
        let mut j = 0;
        while j < i {
            if crate::value::refuses(&spans[i], &spans[j]) {
                return true;
            }
            j += 1;
        }
        i += 1;
    }
    false
}

/// The views a fast entry's call lends (`TypedFn::quick`), given back together: the bars the
/// ordinary call's `Lending` and `LeafBar` put up (`LENT` for each view lent, `LEAF` for a leaf)
/// in one, and its views made the ones a lending inside the call sees (`Quick::lent`). `end`
/// gives everything back; its drop does, when it is not ended (a panic of the closure).
struct QuickLent {
    /// The bars it put up.
    by: u64,
}

impl QuickLent {
    /// Lends the `n` views of a call of `args` to a function of `signature`, the engine barred
    /// as the ordinary call bars it; `None`, with nothing done, when anything bars the engine
    /// already (a view lent: only the ordinary call sees what the views out are, `VIEWS`).
    #[inline(always)]
    fn lend(args: &[Value<'_>], signature: &'static Signature, n: u64, leaf: bool) -> Option<QuickLent> {
        if barred() != 0 {
            return None;
        }
        let by = LENT * n + if leaf { LEAF } else { 0 };
        bar(by);
        if n != 0 {
            Quick::lent(args, signature);
        }
        Some(QuickLent { by })
    }

    /// The leaf's bar taken back (the closure has returned), the views still out.
    #[inline(always)]
    fn unleaf(&mut self) {
        if self.by >= LEAF {
            unbar(LEAF);
            self.by -= LEAF;
        }
    }

    /// Everything given back.
    #[inline(always)]
    fn end(self) {
        self.give_back();
        core::mem::forget(self);
    }

    #[inline(always)]
    fn give_back(&self) {
        unbar(self.by);
        // Views were lent (`LENT`'s part), so `Quick` was set.
        if self.by & (LEAF - 1) != 0 {
            Quick::clear();
        }
    }
}

impl Drop for QuickLent {
    fn drop(&mut self) {
        self.give_back();
    }
}

impl<T: Elem> Param for &[T] {
    type Item<'a> = &'a [T];
    type Hold<'e> = ViewHold;
    type Raw = NoRaw;
    const TYPE: TypeDesc = TypeDesc { kind: TypeKind::View, elem: T::KIND as u8, flags: 0 };
    const RAW: bool = false;
    const LENDS: bool = true;
    #[inline]
    fn hold<'e>(_: &Call<'_, 'e>, v: &Value<'e>, _: usize) -> Result<ViewHold, Bad<'e>> {
        view_hold::<T>(v)
    }
    #[inline]
    fn lend<'a, 'e: 'a>(hold: &'a mut ViewHold, _: &'a Call<'a, 'e>) -> Result<&'a [T], Bad<'e>> {
        view_lend(hold, false)?;
        // SAFETY: `len` aligned elements of a live buffer (the caller's frame holds the array),
        // which never moves or shrinks; borrowed by buffer until the call's `Lending` gives it
        // back, once the closure has returned and nothing of its result borrows the slice
        // (`IntoJs::BORROWS`), and no JS runs meanwhile (`View`).
        Ok(unsafe { core::slice::from_raw_parts(hold.ptr as *const T, hold.len) })
    }
    fn from_raw(raw: NoRaw) -> &'static [T] {
        match raw {}
    }
    const QUICK: bool = true;
    #[inline(always)]
    fn quick<'e>(_: &Call<'_, 'e>, v: &Value<'e>) -> Option<ViewHold> {
        view_quick::<T>(v)
    }
    #[inline(always)]
    fn quick_lend<'a, 'e: 'a>(hold: &'a mut ViewHold, _: &'a Call<'a, 'e>) -> Option<&'a [T]> {
        // SAFETY: as `lend`'s, the buffer borrowed by the call's `QuickLent` (`Quick`).
        Some(unsafe { core::slice::from_raw_parts(hold.ptr as *const T, hold.len) })
    }
    #[inline(always)]
    fn quick_views(_: &ViewHold) -> u64 {
        1
    }
    #[inline(always)]
    fn quick_span(hold: &ViewHold, v: &Value<'_>) -> (usize, usize, bool) {
        view_span(hold, v, false)
    }
}

impl<T: Elem> Param for &mut [T] {
    type Item<'a> = &'a mut [T];
    type Hold<'e> = ViewHold;
    type Raw = NoRaw;
    const TYPE: TypeDesc = TypeDesc { kind: TypeKind::View, elem: T::KIND as u8, flags: TypeDesc::MUTABLE };
    const RAW: bool = false;
    const LENDS: bool = true;
    #[inline]
    fn hold<'e>(_: &Call<'_, 'e>, v: &Value<'e>, _: usize) -> Result<ViewHold, Bad<'e>> {
        view_hold::<T>(v)
    }
    #[inline]
    fn lend<'a, 'e: 'a>(hold: &'a mut ViewHold, _: &'a Call<'a, 'e>) -> Result<&'a mut [T], Bad<'e>> {
        view_lend(hold, true)?;
        // SAFETY: as for `&[T]`, and no other view of the buffer is out (`View`).
        Ok(unsafe { core::slice::from_raw_parts_mut(hold.ptr as *mut T, hold.len) })
    }
    fn from_raw(raw: NoRaw) -> &'static mut [T] {
        match raw {}
    }
    const QUICK: bool = true;
    #[inline(always)]
    fn quick<'e>(_: &Call<'_, 'e>, v: &Value<'e>) -> Option<ViewHold> {
        view_quick::<T>(v)
    }
    #[inline(always)]
    fn quick_lend<'a, 'e: 'a>(hold: &'a mut ViewHold, _: &'a Call<'a, 'e>) -> Option<&'a mut [T]> {
        // SAFETY: as `lend`'s, the buffer borrowed by the call's `QuickLent`, the call refused
        // where another of its views aliases this one (`views_clash`).
        Some(unsafe { core::slice::from_raw_parts_mut(hold.ptr as *mut T, hold.len) })
    }
    #[inline(always)]
    fn quick_views(_: &ViewHold) -> u64 {
        1
    }
    #[inline(always)]
    fn quick_span(hold: &ViewHold, v: &Value<'_>) -> (usize, usize, bool) {
        view_span(hold, v, true)
    }
}

// --- host types

/// The type of a host type's parameter in a signature, and of a method's `this`.
#[doc(hidden)]
pub const HOST: TypeDesc = TypeDesc::of(TypeKind::Host);
const HOST_THIS: TypeDesc = TypeDesc { kind: TypeKind::Host, elem: 0, flags: TypeDesc::THIS };

/// An instance of a host class held for the call: its object (so that its `T` lives through
/// whatever the function runs) and where the `T` is.
#[doc(hidden)]
pub struct HostHold<'e, T: 'static> {
    _object: Value<'e>,
    at: *const T,
}

impl<T: 'static> HostHold<'_, T> {
    #[doc(hidden)]
    pub fn get(&self) -> &T {
        // SAFETY: the `T` of the object this holds, alive while it is, never borrowed mutably.
        unsafe { &*self.at }
    }
}

/// Reads a host type's parameter: an instance of any [`Class`] of `T`.
#[doc(hidden)]
pub fn host_hold<'e, T: 'static>(v: &Value<'e>) -> Result<HostHold<'e, T>, Bad<'e>> {
    let data = tsundere_core::host::data(v.handle()).ok_or(Bad::NotA(short_name::<T>()))?;
    // SAFETY: the object is alive while `v` is borrowed; the record is only read.
    let at = unsafe { (*data).downcast_ref::<crate::class::Host<T>>() }.map(|h| h.value).ok_or(Bad::NotA(short_name::<T>()))?;
    Ok(HostHold { _object: v.clone(), at })
}

/// A Rust type's last name (`Sprite` of `game::Sprite`), for the messages.
fn short_name<T>() -> &'static str {
    let full = core::any::type_name::<T>();
    let base = full.split('<').next().unwrap_or(full);
    base.rsplit("::").next().unwrap_or(base)
}

/// Declares Rust types whose values JS objects own (instances of a [`Class`](crate::Class) of
/// them) as parameters of typed functions: `&T` is then a parameter that takes an instance of
/// any class of `T` (a TypeError for any other value) and lends its `T` for the call, the object
/// held meanwhile. A [`Class`](crate::Class)'s methods get their instance's `&T` without it.
///
/// ```
/// # use std::cell::Cell;
/// # use tsundere_vm::Engine;
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// struct Body {
///     x: Cell<f64>,
/// }
/// tsundere_vm::host_type!(Body);
///
/// let engine = Engine::new()?;
/// let ctx = engine.context();
/// let body = ctx.class::<Body>("Body");
/// let g = ctx.global();
/// g.set(&ctx, "a", body.wrap(&ctx, Body { x: Cell::new(1.0) }))?;
/// g.set(&ctx, "b", body.wrap(&ctx, Body { x: Cell::new(4.0) }))?;
/// g.set(&ctx, "gap", ctx.function("gap", |a: &Body, b: &Body| b.x.get() - a.x.get()))?;
/// ctx.eval("globalThis.r = gap(a, b);", "app.js")?;
/// assert_eq!(g.get(&ctx, "r")?.as_number(), Some(3.0));
/// // Anything else is refused, naming the type.
/// let e = ctx.eval("gap(a, {})", "app.js").unwrap_err();
/// assert_eq!(e.to_string(), "Uncaught TypeError: gap: argument 2 is an object, not a Body");
/// # Ok(())
/// # }
/// ```
#[macro_export]
macro_rules! host_type {
    ($($t:ty),+ $(,)?) => {$(
        impl $crate::Param for &$t {
            type Item<'a> = &'a $t;
            type Hold<'e> = $crate::__private::HostHold<'e, $t>;
            type Raw = $crate::__private::NoRaw;
            const TYPE: $crate::TypeDesc = $crate::__private::HOST;
            const RAW: bool = false;
            #[inline]
            fn hold<'e>(_: &$crate::__private::Call<'_, 'e>, v: &$crate::Value<'e>, _: usize) -> ::core::result::Result<Self::Hold<'e>, $crate::__private::Bad<'e>> {
                $crate::__private::host_hold::<$t>(v)
            }
            #[inline]
            fn lend<'a, 'e: 'a>(hold: &'a mut Self::Hold<'e>, _: &'a $crate::__private::Call<'a, 'e>) -> ::core::result::Result<&'a $t, $crate::__private::Bad<'e>> {
                ::core::result::Result::Ok(hold.get())
            }
            fn from_raw(raw: $crate::__private::NoRaw) -> &'static $t {
                match raw {}
            }
        }
    )+};
}

// ---------------------------------------------------------------------------------------------
// Owned conversions: a callback's result, a typed field

/// A type a JS value converts into by the rules of the parameters, owned: what a
/// [`Callback`](crate::Callback)'s result is read as (`()` takes any value and ignores it).
pub trait FromJs<'e>: Sized {
    #[doc(hidden)]
    fn from_js(ctx: &Context<'e>, v: &Value<'e>) -> Result<Self, Bad<'e>>;
}

// ---------------------------------------------------------------------------------------------
// Results

/// What a typed function answers when it is not called (`Missing::Empty`).
#[doc(hidden)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Empty {
    Undefined,
    Null,
    False,
    Zero,
    EmptyString,
}

fn empty_value<'e>(ctx: &Context<'e>, e: Empty) -> Value<'e> {
    match e {
        Empty::Undefined => Value::undefined(),
        Empty::Null => Value::null(),
        Empty::False => Value::from(false),
        Empty::Zero => Value::from(0),
        Empty::EmptyString => ctx.string("").unwrap_or_default(),
    }
}

/// A type a typed function can return, and a [`Callback`](crate::Callback)'s argument: how it
/// becomes a JS value (the crate's table, "Typed functions").
pub trait IntoJs<'a> {
    /// Its type in the function's signature.
    #[doc(hidden)]
    const TYPE: TypeDesc;
    /// What a call that is not made answers (`Missing::Empty`).
    #[doc(hidden)]
    const EMPTY: Empty;
    /// It can throw (a `Result`).
    #[doc(hidden)]
    const FALLIBLE: bool;
    /// It has a raw form.
    #[doc(hidden)]
    const RAW: bool;
    /// It may hold a borrow of what the call was lent (a `fn`'s `&'a str` result can be text in
    /// a view's bytes), so it is made while the views are still lent: no JS may run to make it.
    /// A result that holds none is made after the views are given back, free to run JS (a
    /// `make`'s closure).
    #[doc(hidden)]
    const BORROWS: bool = true;
    #[doc(hidden)]
    type Raw: Copy;
    /// The value, or (`Err`) a value to throw.
    #[doc(hidden)]
    fn into_js(self, ctx: &Context<'a>) -> Result<Value<'a>, Value<'a>>;
    /// The raw form, or a value to throw.
    #[doc(hidden)]
    fn into_raw(self, ctx: &Context<'a>) -> Result<Self::Raw, Value<'a>>;
}

/// A result of no raw form.
macro_rules! no_raw {
    ($a:lifetime) => {
        const RAW: bool = false;
        type Raw = NoRaw;
        fn into_raw(self, _: &Context<$a>) -> Result<NoRaw, Value<$a>> {
            unreachable!("a result of no raw form")
        }
    };
}

/// A number or a boolean result: raw as itself.
macro_rules! scalar_result {
    ($t:ty, $kind:ident, $empty:ident, |$x:ident| $make:expr) => {
        impl<'a> IntoJs<'a> for $t {
            const TYPE: TypeDesc = TypeDesc::of(TypeKind::$kind);
            const EMPTY: Empty = Empty::$empty;
            const FALLIBLE: bool = false;
            const RAW: bool = true;
            const BORROWS: bool = false;
            type Raw = $t;
            #[inline(always)]
            fn into_js(self, _: &Context<'a>) -> Result<Value<'a>, Value<'a>> {
                let $x = self;
                Ok(Value::new($make))
            }
            #[inline(always)]
            fn into_raw(self, _: &Context<'a>) -> Result<$t, Value<'a>> {
                Ok(self)
            }
        }
    };
}

scalar_result!(f64, F64, Zero, |x| Handle::number(x));
scalar_result!(f32, F32, Zero, |x| Handle::number(x as f64));
scalar_result!(i32, I32, Zero, |x| Handle::int(x));
scalar_result!(u32, U32, Zero, |x| Handle::integer(x as i64));
scalar_result!(i16, I16, Zero, |x| Handle::int(x as i32));
scalar_result!(u16, U16, Zero, |x| Handle::int(x as i32));
scalar_result!(i8, I8, Zero, |x| Handle::int(x as i32));
scalar_result!(u8, U8, Zero, |x| Handle::int(x as i32));
scalar_result!(i64, I64, Zero, |x| Handle::integer(x));
scalar_result!(u64, U64, Zero, |x| if x <= i64::MAX as u64 { Handle::integer(x as i64) } else { Handle::number(x as f64) });
scalar_result!(bool, Bool, False, |x| Handle::bool(x));

impl<'a> IntoJs<'a> for () {
    const TYPE: TypeDesc = TypeDesc::of(TypeKind::Undefined);
    const EMPTY: Empty = Empty::Undefined;
    const FALLIBLE: bool = false;
    const RAW: bool = true;
    const BORROWS: bool = false;
    type Raw = ();
    #[inline(always)]
    fn into_js(self, _: &Context<'a>) -> Result<Value<'a>, Value<'a>> {
        Ok(Value::undefined())
    }
    #[inline(always)]
    fn into_raw(self, _: &Context<'a>) -> Result<(), Value<'a>> {
        Ok(())
    }
}

/// A string of this text: a RangeError past the engine's longest string.
fn string<'a>(ctx: &Context<'a>, s: &str) -> Result<Value<'a>, Value<'a>> {
    ctx.string(s).map_err(Exception::into_value)
}

macro_rules! text_result {
    ($($t:ty => |$s:ident| $text:expr),* $(,)?) => {$(
        impl<'a> IntoJs<'a> for $t {
            const TYPE: TypeDesc = TypeDesc::of(TypeKind::String);
            const EMPTY: Empty = Empty::EmptyString;
            const FALLIBLE: bool = false;
            fn into_js(self, ctx: &Context<'a>) -> Result<Value<'a>, Value<'a>> {
                let $s = self;
                string(ctx, $text)
            }
            no_raw!('a);
        }
    )*};
}

text_result! {
    String => |s| &s,
    &str => |s| s,
    Box<str> => |s| &s,
    Cow<'_, str> => |s| &s,
    // A C string's bytes, those that are not UTF-8 replaced (U+FFFD).
    &CStr => |s| &s.to_string_lossy(),
}

impl<'a> IntoJs<'a> for Value<'a> {
    const TYPE: TypeDesc = TypeDesc::of(TypeKind::Value);
    const EMPTY: Empty = Empty::Undefined;
    const FALLIBLE: bool = false;
    const BORROWS: bool = false;
    #[inline(always)]
    fn into_js(self, _: &Context<'a>) -> Result<Value<'a>, Value<'a>> {
        Ok(self)
    }
    no_raw!('a);
}

impl<'a, T: IntoJs<'a>> IntoJs<'a> for Option<T> {
    const TYPE: TypeDesc = { TypeDesc { flags: T::TYPE.flags | TypeDesc::OPTIONAL, ..T::TYPE } };
    const EMPTY: Empty = Empty::Null;
    const FALLIBLE: bool = T::FALLIBLE;
    const BORROWS: bool = T::BORROWS;
    /// `None` is null.
    #[inline(always)]
    fn into_js(self, ctx: &Context<'a>) -> Result<Value<'a>, Value<'a>> {
        match self {
            Some(x) => x.into_js(ctx),
            None => Ok(Value::null()),
        }
    }
    no_raw!('a);
}

impl<'a, T: IntoJs<'a>, E: IntoThrow<'a>> IntoJs<'a> for Result<T, E> {
    const TYPE: TypeDesc = T::TYPE;
    const EMPTY: Empty = T::EMPTY;
    const FALLIBLE: bool = true;
    const RAW: bool = T::RAW;
    const BORROWS: bool = T::BORROWS || E::BORROWS;
    type Raw = T::Raw;
    /// `Err` is thrown.
    #[inline(always)]
    fn into_js(self, ctx: &Context<'a>) -> Result<Value<'a>, Value<'a>> {
        match self {
            Ok(x) => x.into_js(ctx),
            Err(e) => Err(e.into_thrown(ctx)),
        }
    }
    #[inline(always)]
    fn into_raw(self, ctx: &Context<'a>) -> Result<T::Raw, Value<'a>> {
        match self {
            Ok(x) => x.into_raw(ctx),
            Err(e) => Err(e.into_thrown(ctx)),
        }
    }
}

/// A fresh typed array of `T`'s kind over a copy of these elements: one that fits a cell made at
/// once inside a call of this context (`Context::made`), any other through an entry.
#[inline]
fn typed_of<'a, T: Elem>(ctx: &Context<'a>, items: &[T]) -> Result<Value<'a>, Value<'a>> {
    // SAFETY: numbers read as their bytes.
    let bytes = unsafe { core::slice::from_raw_parts(items.as_ptr() as *const u8, size_of_val(items)) };
    if let Some(t) = ctx.made(|| crate::shared::typed_array_small(T::KIND, bytes)) {
        return Ok(Value::new(t));
    }
    ctx.typed_array(T::KIND, bytes).map_err(Exception::into_value)
}

impl<'a, T: Elem, const N: usize> IntoJs<'a> for [T; N] {
    const TYPE: TypeDesc = TypeDesc { kind: TypeKind::View, elem: T::KIND as u8, flags: 0 };
    const EMPTY: Empty = Empty::Undefined;
    const FALLIBLE: bool = false;
    const BORROWS: bool = false;
    /// A fresh typed array of the elements' kind (`[f32; 3]`: a `Float32Array` of 3).
    fn into_js(self, ctx: &Context<'a>) -> Result<Value<'a>, Value<'a>> {
        typed_of(ctx, &self)
    }
    no_raw!('a);
}

impl<'a, T: Elem> IntoJs<'a> for Vec<T> {
    const TYPE: TypeDesc = TypeDesc { kind: TypeKind::View, elem: T::KIND as u8, flags: 0 };
    const EMPTY: Empty = Empty::Undefined;
    const FALLIBLE: bool = false;
    const BORROWS: bool = false;
    fn into_js(self, ctx: &Context<'a>) -> Result<Value<'a>, Value<'a>> {
        typed_of(ctx, &self)
    }
    no_raw!('a);
}

impl<'a, T: Elem> IntoJs<'a> for Box<[T]> {
    const TYPE: TypeDesc = TypeDesc { kind: TypeKind::View, elem: T::KIND as u8, flags: 0 };
    const EMPTY: Empty = Empty::Undefined;
    const FALLIBLE: bool = false;
    const BORROWS: bool = false;
    fn into_js(self, ctx: &Context<'a>) -> Result<Value<'a>, Value<'a>> {
        typed_of(ctx, &self)
    }
    no_raw!('a);
}

macro_rules! tuple_result {
    ($n:literal; $($t:ident $x:ident),+) => {
        impl<'a, $($t: IntoJs<'a>),+> IntoJs<'a> for ($($t,)+) {
            const TYPE: TypeDesc = TypeDesc { kind: TypeKind::Array, elem: $n, flags: 0 };
            const EMPTY: Empty = Empty::Undefined;
            const FALLIBLE: bool = false $(|| $t::FALLIBLE)+;
            const BORROWS: bool = false $(|| $t::BORROWS)+;
            /// A fresh array of the values.
            fn into_js(self, ctx: &Context<'a>) -> Result<Value<'a>, Value<'a>> {
                let ($($x,)+) = self;
                Ok(ctx.array_of([$($x.into_js(ctx)?),+]))
            }
            no_raw!('a);
        }
    };
}

tuple_result!(1; A a);
tuple_result!(2; A a, B b);
tuple_result!(3; A a, B b, C c);
tuple_result!(4; A a, B b, C c, D d);

impl<'a> IntoJs<'a> for Persistent {
    const TYPE: TypeDesc = TypeDesc::of(TypeKind::Made);
    const EMPTY: Empty = Empty::Undefined;
    const FALLIBLE: bool = false;
    const BORROWS: bool = false;
    /// The value it keeps (no longer kept by it).
    fn into_js(self, ctx: &Context<'a>) -> Result<Value<'a>, Value<'a>> {
        Ok(self.get(ctx))
    }
    no_raw!('a);
}

/// A result made with the call's context, by a closure: what a typed closure returns for a value
/// it makes (a host object, an object of its own), since a closure's result cannot borrow the
/// context it was given (Rust cannot say that it lives as long as the arguments; a `fn` can, and
/// returns the `Value`). See [`make`].
pub struct Make<F>(F);

/// A result made with the call's context: `make(move |ctx| sprite.wrap(ctx, Sprite::at(x)))`.
/// The closure runs after the function, when its result is made, and after the views the function
/// was lent are given back: it may make values and run JS. It owns what it captures (`'static`),
/// so it cannot keep a view (a slice, text) past the call; a `make` inside a result that may
/// borrow (a tuple with text) runs while the views are lent, and may not run JS then.
pub fn make<F>(f: F) -> Make<F>
where
    F: for<'b> FnOnce(&Context<'b>) -> Value<'b> + 'static,
{
    Make(f)
}

impl<'a, F> IntoJs<'a> for Make<F>
where
    F: for<'b> FnOnce(&Context<'b>) -> Value<'b> + 'static,
{
    const TYPE: TypeDesc = TypeDesc::of(TypeKind::Made);
    const EMPTY: Empty = Empty::Undefined;
    const FALLIBLE: bool = false;
    const BORROWS: bool = false;
    fn into_js(self, ctx: &Context<'a>) -> Result<Value<'a>, Value<'a>> {
        Ok((self.0)(ctx))
    }
    no_raw!('a);
}

// ---------------------------------------------------------------------------------------------
// What a function throws

/// A type a typed function's `Err` can be: how it becomes the value thrown. Implemented for a
/// [`Value`], an [`Exception`] (its value, with its stack), an [`Error`], a [`Throw`], and text
/// (`String`, `&str`, a boxed `std::error::Error`: a new `Error` of that message). A host's own
/// error type implements it too.
pub trait IntoThrow<'a> {
    /// The value to throw, made in `ctx` when it is new.
    fn into_thrown(self, ctx: &Context<'a>) -> Value<'a>;
    /// It may hold a borrow of what a typed function was lent (`IntoJs::BORROWS`): a host's own
    /// type is taken to, so its `into_thrown` runs while the views are still lent.
    #[doc(hidden)]
    const BORROWS: bool = true;
}

impl<'a> IntoThrow<'a> for Value<'a> {
    fn into_thrown(self, _: &Context<'a>) -> Value<'a> {
        self
    }
    const BORROWS: bool = false;
}

impl<'a> IntoThrow<'a> for Exception<'a> {
    fn into_thrown(self, _: &Context<'a>) -> Value<'a> {
        self.into_value()
    }
    const BORROWS: bool = false;
}

impl<'a> IntoThrow<'a> for Error<'a> {
    fn into_thrown(self, ctx: &Context<'a>) -> Value<'a> {
        self.into_value(ctx)
    }
    const BORROWS: bool = false;
}

impl<'a> IntoThrow<'a> for String {
    fn into_thrown(self, ctx: &Context<'a>) -> Value<'a> {
        ctx.error(ErrorKind::Error, &self)
    }
    const BORROWS: bool = false;
}

impl<'a> IntoThrow<'a> for &str {
    fn into_thrown(self, ctx: &Context<'a>) -> Value<'a> {
        ctx.error(ErrorKind::Error, self)
    }
}

impl<'a> IntoThrow<'a> for Box<dyn std::error::Error> {
    fn into_thrown(self, ctx: &Context<'a>) -> Value<'a> {
        ctx.error(ErrorKind::Error, &self.to_string())
    }
    const BORROWS: bool = false;
}

impl<'a> IntoThrow<'a> for Box<dyn std::error::Error + Send + Sync> {
    fn into_thrown(self, ctx: &Context<'a>) -> Value<'a> {
        ctx.error(ErrorKind::Error, &self.to_string())
    }
    const BORROWS: bool = false;
}

/// A value a typed function throws, with no lifetime: a new error of a kind and a message, or the
/// value of an [`Exception`] kept (`?` on an operation of the engine converts into it). What a
/// typed closure's `Result` carries, since a closure's result cannot borrow its context.
///
/// ```
/// # use tsundere_vm::{Context, Engine, Throw};
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// let engine = Engine::new()?;
/// let ctx = engine.context();
/// let sqrt = ctx.function("sqrt", |x: f64| if x >= 0.0 { Ok(x.sqrt()) } else { Err(Throw::range_error("sqrt of a number >= 0")) });
/// // `?` keeps what JS threw.
/// let twice = ctx.function("twice", |ctx: &Context, f: tsundere_vm::Value| -> Result<f64, Throw> {
///     let once = f.call(ctx, &tsundere_vm::Value::undefined(), &[])?.to_number(ctx)?;
///     Ok(once * 2.0)
/// });
/// let g = ctx.global();
/// g.set(&ctx, "sqrt", sqrt)?;
/// g.set(&ctx, "twice", twice)?;
/// ctx.eval("try { sqrt(-1) } catch (e) { globalThis.seen = e.name }", "app.js")?;
/// assert_eq!(g.get(&ctx, "seen")?.to_string(&ctx)?, "RangeError");
/// ctx.eval("try { twice(() => { throw 7 }) } catch (e) { globalThis.kept = e }", "app.js")?;
/// assert_eq!(g.get(&ctx, "kept")?.as_number(), Some(7.0));
/// # Ok(())
/// # }
/// ```
pub struct Throw(Thrown);

enum Thrown {
    New(ErrorKind, Cow<'static, str>),
    Kept(Persistent),
}

impl Throw {
    /// A new error of `kind` with `message`, made when it is thrown.
    pub fn new(kind: ErrorKind, message: impl Into<Cow<'static, str>>) -> Throw {
        Throw(Thrown::New(kind, message.into()))
    }

    /// A new `Error`.
    pub fn error(message: impl Into<Cow<'static, str>>) -> Throw {
        Throw::new(ErrorKind::Error, message)
    }

    /// A new `TypeError`.
    pub fn type_error(message: impl Into<Cow<'static, str>>) -> Throw {
        Throw::new(ErrorKind::Type, message)
    }

    /// A new `RangeError`.
    pub fn range_error(message: impl Into<Cow<'static, str>>) -> Throw {
        Throw::new(ErrorKind::Range, message)
    }

    /// The value to throw, in `ctx`.
    pub fn into_value<'e>(self, ctx: &Context<'e>) -> Value<'e> {
        match self.0 {
            Thrown::New(kind, message) => ctx.error(kind, &message),
            Thrown::Kept(p) => p.get(ctx),
        }
    }
}

impl<'a> IntoThrow<'a> for Throw {
    fn into_thrown(self, ctx: &Context<'a>) -> Value<'a> {
        self.into_value(ctx)
    }
    const BORROWS: bool = false;
}

impl From<Exception<'_>> for Throw {
    /// The exception's value, kept (it is thrown as it was, its stack with it).
    fn from(e: Exception<'_>) -> Throw {
        Throw(Thrown::Kept(Persistent::live(e.value().handle())))
    }
}

impl From<Error<'_>> for Throw {
    /// A thrown value kept; a compile or load error as the SyntaxError of its text
    /// ([`Error::into_value`]); anything else as an `Error` of its text.
    fn from(e: Error<'_>) -> Throw {
        match e {
            Error::Thrown(e) => Throw::from(e),
            Error::Compile(m) | Error::Load(m) => Throw::new(ErrorKind::Syntax, m),
            e => Throw::error(e.to_string()),
        }
    }
}

impl From<&str> for Throw {
    /// An `Error` of this message.
    fn from(message: &str) -> Throw {
        Throw::error(message.to_owned())
    }
}

impl From<String> for Throw {
    /// An `Error` of this message.
    fn from(message: String) -> Throw {
        Throw::error(message)
    }
}

impl core::fmt::Debug for Throw {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match &self.0 {
            Thrown::New(kind, message) => f.debug_struct("Throw").field("kind", kind).field("message", message).finish(),
            Thrown::Kept(p) => f.debug_tuple("Throw").field(p).finish(),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The functions

/// What a typed function does when it is called with fewer arguments than it requires (the
/// count of its parameters up to its last one that is not an `Option`).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Missing {
    /// A TypeError naming the function and the counts (the default).
    #[default]
    Throw,
    /// The function is not called: the call answers its result type's empty value (undefined
    /// for `()` and most others, `false`, `0`, `""`, null for an `Option`). The rule of the C++
    /// bridges of a host this API grew from, where a handler checks its argument count first.
    Empty,
}

/// How [`Context::function_with`] makes a typed function.
#[derive(Clone, Copy, Debug, Default)]
pub struct FunctionOptions {
    missing: Missing,
    leaf: bool,
    length: Option<u8>,
}

impl FunctionOptions {
    /// The defaults: too few arguments a TypeError, not a leaf, the `length` of the arguments
    /// required.
    pub const fn new() -> FunctionOptions {
        FunctionOptions { missing: Missing::Throw, leaf: false, length: None }
    }

    /// What a call with too few arguments gets.
    pub const fn missing(self, missing: Missing) -> FunctionOptions {
        FunctionOptions { missing, ..self }
    }

    /// The function is a leaf: it promises not to enter the engine while its closure runs (no
    /// value made, nothing called, no context made or dropped), and the engine holds it to that
    /// (an entry panics). What compiled code could call with no exit path (the repository's
    /// docs/jit.md, "Typed native functions": not built). Its arguments are converted and its
    /// result made outside the promise, as for any typed function.
    pub const fn leaf(self) -> FunctionOptions {
        FunctionOptions { leaf: true, ..self }
    }

    /// The function's `length` as JS reads it, in place of the count of the arguments it
    /// requires.
    pub const fn length(self, length: u8) -> FunctionOptions {
        FunctionOptions { length: Some(length), ..self }
    }
}

/// A typed function: a closure or a `fn` whose parameters are [`Param`]s and whose result is an
/// [`IntoJs`], made into a JS function by [`Context::function`]. `M` is the form of its
/// parameters (`fn(u32, &str)`), which Rust infers: a closure's parameters are written with
/// their types (`|id: u32, name: &str|`), and its result is any [`IntoJs`].
///
/// A closure's result cannot borrow what it was lent (its context, a value, text): Rust gives
/// a closure's parameters lifetimes of their own and cannot tie its result to them. A result it
/// makes with the context is a [`Make`]; an error it throws a [`Throw`]; a `fn` (with its
/// lifetime named) returns a `Value` or an `Exception` as it is.
pub trait TypedFn<M>: 'static {
    /// The signature: the parameters' types and the result's, the raw entry.
    #[doc(hidden)]
    const SIGNATURE: Signature;
    /// The fast entry (`HostFn::fast`, `fast_entry`), when every parameter is `Param::QUICK`.
    #[doc(hidden)]
    const FAST: Option<FastCall>;
    /// What a call that is not made answers (`IntoJs::EMPTY` of the result).
    #[doc(hidden)]
    const EMPTY: Empty;
    /// The call: the arguments converted, the closure run, its result made.
    #[doc(hidden)]
    fn invoke<'e>(&self, call: &Call<'_, 'e>) -> Result<Value<'e>, Value<'e>>;
    /// `invoke` when every argument converts by `Param::quick`; `None`, with nothing done, when
    /// one does not or there are fewer than the function requires.
    #[doc(hidden)]
    fn quick<'e>(&self, call: &Call<'_, 'e>) -> Option<Result<Value<'e>, Value<'e>>>;
}

/// A typed method of a [`Class`]: a closure or a `fn` of the instance's `&T` and [`Param`]s,
/// whose result is an [`IntoJs`] (as a [`TypedFn`]'s).
pub trait TypedMethod<T: 'static, M>: 'static {
    #[doc(hidden)]
    const SIGNATURE: Signature;
    #[doc(hidden)]
    fn invoke<'e>(&self, this: &T, call: &Call<'_, 'e>) -> Result<Value<'e>, Value<'e>>;
}

/// What every typed function's state starts with.
pub(crate) struct Head {
    /// The function's signature: `HostFn::signature` points here.
    signature: Signature,
    name: Box<str>,
    leaf: bool,
    empty: bool,
    inner: *const Inner,
    /// The engine's VM (`Inner::vm`), which a fast entry makes enterable first.
    vm: *mut tsundere_core::Vm,
    context: u32,
    /// The function's `HostFn::call`: what its fast entry makes of a call it does not take.
    call: HostCall,
    /// Its quick call (`quick_entry`), when it has a fast entry: what `call_plain` makes.
    quick: Option<QuickCall>,
    /// One more owner of the state, for a call (`retain_state`); `finalizer` gives it back.
    retain: unsafe fn(*mut c_void),
    finalizer: Finalizer,
    /// What a call that is not made answers (`TypedFn::EMPTY`).
    none: Empty,
    /// The arguments `call_plain` converted and is making its quick call on, null otherwise.
    passing: Cell<*const u64>,
}

/// A typed function's state, shared by its calls (`Rc`: one more owner for each call, since the
/// function object can be freed by what it runs). `head` first: `create`, which every type
/// shares, writes it through the state's pointer.
#[repr(C)]
pub(crate) struct State<X> {
    head: Head,
    x: X,
}

/// A method's: its class, the message of a `this` that is no instance, the closure.
pub(crate) struct Method<T: 'static, F> {
    class: Class<T>,
    what: String,
    f: F,
}

/// What the making of a typed function takes of its type, a constant per type (`FnEntries`,
/// `MethodEntries`): its signature before the options' flags, its entries, the finalizer of its
/// state. The type's own part of the making is the allocation of its state; the rest is `create`,
/// one body for every type.
pub(crate) struct Entries {
    signature: Signature,
    call: HostCall,
    fast: Option<FastCall>,
    quick: Option<QuickCall>,
    retain: unsafe fn(*mut c_void),
    finalizer: Finalizer,
    none: Empty,
}

/// Whether a function of these parameters is one of numbers and booleans alone (each maybe an
/// `Option`, the context among them): what `call_plain` converts. Every such parameter is
/// `Param::QUICK`, and takes the value `plain_args` makes of its argument.
const fn plain(params: &[TypeDesc]) -> bool {
    let mut i = 0;
    while i < params.len() {
        let t = params[i];
        let scalar = matches!(
            t.kind,
            TypeKind::F64 | TypeKind::F32 | TypeKind::I32 | TypeKind::U32 | TypeKind::I16 | TypeKind::U16 | TypeKind::I8 | TypeKind::U8 | TypeKind::I64 | TypeKind::U64 | TypeKind::Bool
        );
        if !(matches!(t.kind, TypeKind::Context) || scalar && t.flags & !TypeDesc::OPTIONAL == 0) {
            return false;
        }
        i += 1;
    }
    true
}

/// The entries of the typed function `F` of the parameters `M`.
struct FnEntries<F, M>(PhantomData<(F, M)>);

impl<F: TypedFn<M>, M> FnEntries<F, M> {
    /// A function of numbers and booleans has no ordinary call of its own (`call_plain`): its
    /// `invoke` is never made.
    const ENTRIES: Entries = Entries {
        signature: F::SIGNATURE,
        call: if F::FAST.is_some() && plain(F::SIGNATURE.params) { call_plain } else { call_fn::<F, M> },
        fast: F::FAST,
        quick: if F::FAST.is_some() { Some(quick_entry::<F, M>) } else { None },
        retain: retain_state::<F>,
        finalizer: drop_state::<F>,
        none: F::EMPTY,
    };
}

/// The entries of the typed method `F` of a class of `T`.
struct MethodEntries<T, F, M>(PhantomData<(T, F, M)>);

impl<T: 'static, F: TypedMethod<T, M>, M> MethodEntries<T, F, M> {
    const ENTRIES: Entries = Entries {
        signature: F::SIGNATURE,
        call: call_method::<T, F, M>,
        fast: None,
        quick: None,
        retain: retain_state::<Method<T, F>>,
        finalizer: drop_state::<Method<T, F>>,
        none: Empty::Undefined,
    };
}

/// The state of `x`, its head left for `create` to write.
#[inline(always)]
fn state_of<X: 'static>(x: X) -> *mut Head {
    let state = Rc::into_raw(Rc::<State<X>>::new_uninit()) as *mut State<X>;
    // SAFETY: the new allocation, which nothing else sees yet.
    unsafe { (&raw mut (*state).x).write(x) };
    state as *mut Head
}

/// The typed function `f` named `name` (`Context::function_with`).
pub(crate) fn function<'e, F: TypedFn<M>, M>(ctx: &Context<'e>, name: &str, options: FunctionOptions, f: F) -> Value<'e> {
    // SAFETY: the state of `F`, whose entries these are.
    unsafe { create(ctx, name, options, &FnEntries::<F, M>::ENTRIES, state_of(f)) }
}

/// The typed method `f` of `class` named `name` (`Class::method` and its accessors).
pub(crate) fn method<'e, T: 'static, F: TypedMethod<T, M>, M>(ctx: &Context<'e>, name: &str, class: Class<T>, what: String, f: F) -> Value<'e> {
    // SAFETY: as `function`'s.
    unsafe { create(ctx, name, FunctionOptions::new(), &MethodEntries::<T, F, M>::ENTRIES, state_of(Method { class, what, f })) }
}

/// The function object of a typed function over its state, whose head this writes: the
/// signature with the options' flags, the `HostFn`, the `length` (the options', or the arguments
/// the signature requires).
///
/// # Safety
///
/// `head` is the state `state_of` made of a value of the type `entries` belong to, whose head is
/// not written yet; the state's count is handed over to the function object.
#[inline(never)]
unsafe fn create<'e>(ctx: &Context<'e>, name: &str, options: FunctionOptions, entries: &'static Entries, head: *mut Head) -> Value<'e> {
    let s = &entries.signature;
    let empty = options.missing == Missing::Empty;
    let mut flags = s.flags;
    if options.leaf {
        flags |= Signature::LEAF;
    }
    if empty {
        flags |= Signature::MISSING_EMPTY;
    }
    let signature = Signature { params: s.params, result: s.result, required: s.required, flags, raw: s.raw };
    // SAFETY: the state's head, written once, before the function object can see it; the state
    // lives until its finalizer runs, with the function object.
    unsafe {
        head.write(Head {
            signature,
            name: name.into(),
            leaf: options.leaf,
            empty,
            inner: ctx.inner,
            vm: ctx.inner.vm(),
            context: ctx.id,
            call: entries.call,
            quick: entries.quick,
            retain: entries.retain,
            finalizer: entries.finalizer,
            none: entries.none,
            passing: Cell::new(core::ptr::null()),
        })
    };
    let host = HostFn {
        context: ctx.inner as *const Inner as *mut c_void,
        call: entries.call,
        data: head as *mut c_void,
        magic: ctx.id as i32,
        finalizer: Some(entries.finalizer),
        signature: unsafe { &raw const (*head).signature },
        fast: entries.fast,
    };
    let length = options.length.unwrap_or(s.required);
    // A function's shape is its context's (`Function.prototype`).
    Value::new(ctx.enter(false, |_| tsundere_core::host::function(name, length, host)))
}

/// Drops a typed function's state (`HostFn::finalizer`), with its function object.
unsafe extern "C" fn drop_state<X: 'static>(data: *mut c_void) {
    // SAFETY: the `Rc` `state_of` made, its own count given back once.
    finalize(|| drop(unsafe { Rc::from_raw(data as *const State<X>) }));
}

/// One more owner of a typed function's state (`Head::retain`), which `drop_state` gives back.
unsafe fn retain_state<X: 'static>(data: *mut c_void) {
    // SAFETY: the `Rc` `state_of` made, alive while its function object is.
    unsafe { Rc::increment_strong_count(data as *const State<X>) };
}

/// The call of a typed function's state: the VM's call of a host function (`HostFn::call`), as
/// the untyped one's (`engine::call_native`).
///
/// # Safety
///
/// The VM's call of the `HostFn` `create` made over a state of this `X`.
#[inline(always)]
unsafe fn entered<X: 'static>(
    context: *mut c_void,
    data: *mut c_void,
    magic: i32,
    this: u64,
    argc: i32,
    argv: *const u64,
    run: impl for<'c, 'e> FnOnce(&X, &Call<'c, 'e>) -> Result<Value<'e>, Value<'e>>,
) -> u64 {
    // SAFETY: the engine lives while any of its functions can be called, and `data` is the
    // state, alive while the function object is: one more owner for the call.
    let inner = unsafe { &*(context as *const Inner) };
    let p = data as *const State<X>;
    let state = unsafe {
        Rc::increment_strong_count(p);
        Rc::from_raw(p)
    };
    let ctx = Context::view(inner, magic as u32);
    // SAFETY: `this` and the arguments are alive for the call (the caller's frame holds them).
    let (this, args) = unsafe { (Value::borrow_bits(&this), Value::borrow_all(argv, argc)) };
    let head = &state.head;
    let call = Call { ctx: &ctx, this, args, name: &head.name, leaf: head.leaf, empty: head.empty };
    let r = catch_unwind(AssertUnwindSafe(|| run(&state.x, &call)));
    finish(inner, magic as u32, r)
}

/// `HostFn::call` of a typed function. Never inlined: the VM calls it through its pointer, and
/// its one other caller, `slow_call`, would otherwise carry a second copy of the whole call.
#[inline(never)]
unsafe extern "C" fn call_fn<F: TypedFn<M>, M>(context: *mut c_void, data: *mut c_void, magic: i32, this: u64, argc: i32, argv: *const u64) -> u64 {
    // SAFETY: the VM calls the `HostFn` `function` made.
    unsafe { entered::<F>(context, data, magic, this, argc, argv, |f, call| f.invoke(call)) }
}

/// The quick call of a typed function (`quick_entry`): a fast entry's, with where the
/// arguments of the native call JS waits on end given apart from them.
type QuickCall = unsafe extern "C" fn(data: *mut c_void, argv: *const u64, argc: usize, top: *const u64) -> u64;

/// The fast entry of a typed function every parameter of which is `Param::QUICK`
/// (`HostFn::fast`): its quick call on the arguments as the VM holds them, which end where the
/// call's do. A jump: the call itself is `quick_entry`, which `call_plain` makes too.
///
/// # Safety
///
/// `data` is the `HostFn::data` of a function `function` made with this `F`; `argv` points at
/// `argc` live words; the caller keeps the contract of `FastCall`.
unsafe extern "C" fn fast_entry<F: TypedFn<M>, M>(data: *mut c_void, argv: *const u64, argc: usize) -> u64 {
    // SAFETY: the entry's own arguments.
    unsafe { quick_entry::<F, M>(data, argv, argc, argv.add(argc)) }
}

/// The quick call of a typed function every parameter of which is `Param::QUICK`:
/// `TypedFn::quick` on the arguments, in the function's context, and `finish`'s word, as
/// `call_fn`'s; when `quick` takes none of the call (an argument it does not convert, too few),
/// the function's `HostFn::call`, the ordinary call. `this` is undefined for both: no `QUICK`
/// parameter reads it, so the function cannot tell. Unlike `entered`, the quick call takes no
/// count on the state: the caller holds the function object for the call (`FastCall`), or the
/// state itself (`call_plain`). The VM is made enterable here first (`Vm::native_call_at`), as
/// the VM's own call of a native does before it calls `HostFn::call`: `top` is where the
/// arguments of the call JS waits on end, which are `argv`'s unless `call_plain` converted them.
/// Never inlined: a function has one copy of its call, which both of its callers jump to.
///
/// # Safety
///
/// As `fast_entry`; nothing of the caller's is on the VM's register stack from `top` on.
#[inline(never)]
unsafe extern "C" fn quick_entry<F: TypedFn<M>, M>(data: *mut c_void, argv: *const u64, argc: usize, top: *const u64) -> u64 {
    // SAFETY: the state of the function the caller holds; the engine lives while its functions
    // can be called, and what is made of it here is used only before the call returns.
    let state = unsafe { &*(data as *const State<F>) };
    let head = &state.head;
    let inner: &'static Inner = unsafe { &*head.inner };
    // SAFETY: the caller's promise of `top`: the VM is enterable from here on.
    unsafe { (*head.vm).native_call_at(top, 0) };
    let ctx = Context::view(inner, head.context);
    // SAFETY: `argc` words alive for the call at `argv`, which is never null (`FastCall`); a
    // value is its word.
    let args = unsafe { core::slice::from_raw_parts(argv as *const Value<'static>, argc) };
    let call = Call { ctx: &ctx, this: UNDEFINED, args, name: &head.name, leaf: head.leaf, empty: head.empty };
    match catch_unwind(AssertUnwindSafe(|| state.x.quick(&call))) {
        Ok(Some(r)) => finish(inner, head.context, Ok(r)),
        Err(p) => finish(inner, head.context, Err(p)),
        // SAFETY: the ordinary call of this function, as the VM makes it.
        Ok(None) => unsafe { slow_call(data, argv, argc) },
    }
}

/// The ordinary call of a function whose quick call took none of the call (`quick_entry`), `this`
/// undefined: its `HostFn::call`, read from its state (one body for every function).
///
/// # Safety
///
/// As `fast_entry`, of any typed function's state.
#[cold]
#[inline(never)]
unsafe fn slow_call(data: *mut c_void, argv: *const u64, argc: usize) -> u64 {
    // SAFETY: a typed function's state begins with its head (`State`).
    let head = unsafe { &*(data as *const Head) };
    // SAFETY: `HostFn::call` of this function, with its `HostFn::context` and `magic`.
    unsafe { (head.call)(head.inner as *mut c_void, data, head.context as i32, tsundere_core::host::bits(UNDEFINED.handle()), argc as i32, argv) }
}

/// `HostFn::call` of every typed function of numbers and booleans alone (`plain`), in place of an
/// `invoke` of each: the arguments converted in order by the signature's types (`plain_args`:
/// `hold`'s rules, what they run and refuse), then the function's quick call on what they became,
/// which converts each with nothing run and so takes the call. The quick call is reached only
/// from here once an argument needed converting, so this is the cold half of such a function,
/// and the only one written once.
///
/// The state is held for the call, as `entered` holds it: a conversion can run JS that drops the
/// function. The converted arguments are the call's own, not on the VM's register stack: the
/// quick call is told where the VM's arguments end (`QuickCall`'s `top`), read before anything
/// runs.
///
/// # Safety
///
/// The VM's call of the `HostFn` `create` made over a state whose entries name this call.
unsafe extern "C" fn call_plain(context: *mut c_void, data: *mut c_void, magic: i32, this: u64, argc: i32, argv: *const u64) -> u64 {
    // SAFETY: the engine lives while any of its functions can be called; a typed function's
    // state begins with its head, and is alive while the function object is.
    let inner = unsafe { &*(context as *const Inner) };
    let head = unsafe { &*(data as *const Head) };
    if !argv.is_null() && argv == head.passing.get() {
        // The quick call refused what `plain_args` made: it would come back here for ever.
        tsundere_core::vm::internal_error("internal error: a typed function's quick call refused converted arguments");
    }
    // SAFETY: the VM's own (`Inner::enter`: this is its call of a native function).
    let top = unsafe { (*head.vm).native_call_top() };
    // SAFETY: one more owner for the call, given back below.
    unsafe { (head.retain)(data) };
    let ctx = Context::view(inner, magic as u32);
    // SAFETY: `this` and the arguments are alive for the call (the caller's frame holds them).
    let (this, args) = unsafe { (Value::borrow_bits(&this), Value::borrow_all(argv, argc)) };
    let call = Call { ctx: &ctx, this, args, name: &head.name, leaf: head.leaf, empty: head.empty };
    let mut made = [const { Value::undefined() }; PLAIN_ARGS];
    let word = match catch_unwind(AssertUnwindSafe(|| plain_args(&call, &head.signature, head.none, &mut made))) {
        Ok(Ok(n)) => {
            let quick = head.quick.expect("a plain function has a quick call");
            let passing = head.passing.replace(made.as_ptr() as *const u64);
            // SAFETY: the function's quick call, on `n` words of this frame; `top` is the VM's.
            let word = unsafe { quick(data, made.as_ptr() as *const u64, n, top) };
            head.passing.set(passing);
            word
        }
        Ok(Err(r)) => finish(inner, magic as u32, Ok(r)),
        Err(p) => finish(inner, magic as u32, Err(p)),
    };
    // SAFETY: the count taken above (`drop_state` drops one owner).
    unsafe { (head.finalizer)(data) };
    word
}

/// The most arguments a typed function takes (`arities!`).
const PLAIN_ARGS: usize = 16;

/// The arguments of a call of a function of numbers and booleans (`plain`), converted in order
/// into `made`: each by its parameter's `hold` (a number's ToNumber, an integer's ToInt32, a
/// boolean's ToBoolean; null and undefined kept for an `Option`), as the value that parameter's
/// `quick` then reads the same thing from. How many they are (one for each parameter that takes
/// an argument, undefined for those the call left out), or what the call answers instead: the
/// refusal of an argument (`refuse`), the answer to too few (`missing`).
fn plain_args<'e>(call: &Call<'_, 'e>, signature: &Signature, none: Empty, made: &mut [Value<'e>; PLAIN_ARGS]) -> Result<usize, Result<Value<'e>, Value<'e>>> {
    let required = signature.required as usize;
    if call.args.len() < required {
        return Err(missing(call, required, none));
    }
    let mut at = 0;
    for t in signature.params {
        if !is_arg(*t) {
            continue;
        }
        let v = call.args.get(at).unwrap_or(UNDEFINED);
        let r = if t.flags & TypeDesc::OPTIONAL != 0 && (v.is_undefined() || v.is_null()) {
            Ok(if v.is_null() { Value::null() } else { Value::undefined() })
        } else {
            match t.kind {
                TypeKind::Bool => Ok(Value::from(v.to_bool())),
                TypeKind::F64 | TypeKind::F32 | TypeKind::I64 | TypeKind::U64 => number(call.ctx, v).map(|x| Value::new(Handle::number(x))),
                _ => int32(call.ctx, v).map(|i| Value::new(Handle::int(i))),
            }
        };
        match r {
            Ok(x) => made[at] = x,
            Err(bad) => return Err(Err(refuse(call, at, v, bad))),
        }
        at += 1;
    }
    Ok(at)
}

/// `HostFn::call` of a typed method.
unsafe extern "C" fn call_method<T: 'static, F: TypedMethod<T, M>, M>(context: *mut c_void, data: *mut c_void, magic: i32, this: u64, argc: i32, argv: *const u64) -> u64 {
    // SAFETY: the VM calls the `HostFn` `method` made.
    unsafe {
        entered::<Method<T, F>>(context, data, magic, this, argc, argv, |m, call| {
            // The instance is held for the call, so that its `T` lives through whatever the
            // method runs.
            let this = call.this.clone();
            match this.downcast(m.class) {
                Some(t) => m.f.invoke(t, call),
                None => Err(call.ctx.error(ErrorKind::Type, &m.what)),
            }
        })
    }
}

/// The typed functions and methods of each arity: the raw entry, `TypedFn` (with the body of its
/// fast entry, `quick`) and `TypedMethod`.
macro_rules! typed {
    ($raw:ident; $($p:ident $h:ident $r:ident $v:ident $l:ident,)*) => {

        /// The raw entry of a typed function of these parameters (`Signature::raw`, in a build
        /// with the JIT): the arguments in their raw forms, the result in its.
        ///
        /// # Safety
        ///
        /// `data` is the function's (`HostFn::data`), `status` points at a word; the caller keeps
        /// the contract of `Signature::raw` (the VM ready to be entered unless the function is a
        /// leaf that cannot throw).
        #[allow(improper_ctypes_definitions, clippy::too_many_arguments, unused_variables)]
        unsafe extern "C" fn $raw<F, $($p,)*>(data: *mut c_void, status: *mut u32, $($r: $p::Raw,)*) -> <<F as FnOnce<($($p::Item<'static>,)*)>>::Output as IntoJs<'static>>::Raw
        where
            F: for<'a> Fn<($($p::Item<'a>,)*)> + 'static,
            for<'a> <F as FnOnce<($($p::Item<'a>,)*)>>::Output: IntoJs<'a>,
            $($p: Param,)*
        {
            let p = data as *const State<F>;
            // SAFETY: the state `function` made, alive while its function is: one more owner for
            // the call, as `entered` takes.
            let state = unsafe {
                Rc::increment_strong_count(p);
                Rc::from_raw(p)
            };
            let head = &state.head;
            let leaf = LeafBar::new(head.leaf);
            let r = catch_unwind(AssertUnwindSafe(|| Fn::call(&state.x, ($($p::from_raw($r),)*))));
            drop(leaf);
            // SAFETY: the engine lives while its functions can be called; the context view and
            // what it makes are used only here, before the call returns.
            let inner: &'static Inner = unsafe { &*head.inner };
            match r {
                Ok(out) => {
                    let ctx = Context::view(inner, head.context);
                    match out.into_raw(&ctx) {
                        Ok(raw) => raw,
                        // SAFETY: the VM's state is the caller's to keep enterable (above); the
                        // raw result is a number (zero is one of its values).
                        Err(e) => unsafe {
                            (*inner.vm()).set_pending(e.into_handle());
                            *status = 1;
                            core::mem::zeroed()
                        },
                    }
                }
                Err(panic) => {
                    panicked(inner, head.context, panic);
                    // SAFETY: as above.
                    unsafe {
                        *status = 2;
                        core::mem::zeroed()
                    }
                }
            }
        }

        impl<F, $($p,)*> TypedFn<fn($($p,)*)> for F
        where
            F: Fn<($($p,)*)> + 'static,
            F: for<'a> Fn<($($p::Item<'a>,)*)>,
            for<'a> <F as FnOnce<($($p::Item<'a>,)*)>>::Output: IntoJs<'a>,
            $($p: Param,)*
        {
            const SIGNATURE: Signature = Signature {
                params: &[$($p::TYPE,)*],
                result: <<F as FnOnce<($($p::Item<'static>,)*)>>::Output as IntoJs<'static>>::TYPE,
                required: required(&[$($p::TYPE,)*]),
                flags: if <<F as FnOnce<($($p::Item<'static>,)*)>>::Output as IntoJs<'static>>::FALLIBLE { Signature::FALLIBLE } else { 0 },
                // Compiled code is the raw entry's one caller: none in a build without the JIT.
                raw: if cfg!(feature = "dere") && $($p::RAW &&)* <<F as FnOnce<($($p::Item<'static>,)*)>>::Output as IntoJs<'static>>::RAW {
                    $raw::<F, $($p,)*> as *const ()
                } else {
                    core::ptr::null()
                },
            };

            const FAST: Option<FastCall> = if $($p::QUICK &&)* true { Some(fast_entry::<F, fn($($p,)*)> as FastCall) } else { None };

            const EMPTY: Empty = <<F as FnOnce<($($p::Item<'static>,)*)>>::Output as IntoJs<'static>>::EMPTY;

            /// `invoke` with `quick` for `hold`: nothing converts by running JS or refuses, so
            /// the order of the conversions cannot be seen. The views are lent as `invoke` lends
            /// them, the engine barred the same way, before the closure and given back after it
            /// (before its result is made unless the result may borrow them), with their bytes
            /// found only when two of them could alias or a lending inside the call asks
            /// (`QuickLent`, `Quick`). `None` before anything is done when an argument does not
            /// convert so, when two views alias (the ordinary call's refusal), when anything bars
            /// the engine already, or when the arguments are fewer than required (`Missing` is
            /// `invoke`'s).
            #[inline(always)]
            #[allow(unused_mut, unused_variables)]
            fn quick<'e>(&self, call: &Call<'_, 'e>) -> Option<Result<Value<'e>, Value<'e>>> {
                let required = <Self as TypedFn<fn($($p,)*)>>::SIGNATURE.required as usize;
                if call.args.len() < required {
                    return None;
                }
                let mut at = 0usize;
                $(
                    let ($v, $l) = source::<$p>(call, &mut at);
                    let mut $h = $p::quick(call, $v)?;
                )*
                let views = 0 $(+ $p::LENDS as usize)*;
                if views == 0 {
                    $(
                        let $r = $p::quick_lend(&mut $h, call)?;
                    )*
                    let leaf = LeafBar::new(call.leaf);
                    let out = Fn::call(self, ($($r,)*));
                    drop(leaf);
                    return Some(rebind(out.into_js(call.ctx)));
                }
                if views > 1 && views_clash([$($p::quick_span(&$h, $v)),*]) {
                    return None;
                }
                let n = 0 $(+ $p::quick_views(&$h))*;
                let mut lent = QuickLent::lend(call.args, const { &<Self as TypedFn<fn($($p,)*)>>::SIGNATURE }, n, call.leaf)?;
                $(
                    let $r = $p::quick_lend(&mut $h, call)?;
                )*
                let out = Fn::call(self, ($($r,)*));
                if <<F as FnOnce<($($p::Item<'static>,)*)>>::Output as IntoJs<'static>>::BORROWS {
                    lent.unleaf();
                    let r = rebind(out.into_js(call.ctx));
                    lent.end();
                    Some(r)
                } else {
                    lent.end();
                    Some(rebind(out.into_js(call.ctx)))
                }
            }

            #[inline(always)]
            #[allow(unused_mut, unused_variables)]
            fn invoke<'e>(&self, call: &Call<'_, 'e>) -> Result<Value<'e>, Value<'e>> {
                let required = <Self as TypedFn<fn($($p,)*)>>::SIGNATURE.required as usize;
                if call.args.len() < required {
                    return missing(call, required, <<F as FnOnce<($($p::Item<'e>,)*)>>::Output as IntoJs<'e>>::EMPTY);
                }
                let mut at = 0usize;
                $(
                    let ($v, $l) = source::<$p>(call, &mut at);
                    let mut $h = match $p::hold(call, $v, $l) {
                        Ok(h) => h,
                        Err(bad) => return Err(refuse(call, $l, $v, bad)),
                    };
                )*
                let mut lent = Lending::new(false $(|| $p::LENDS)*);
                $(
                    let $r = match $p::lend(&mut $h, call) {
                        Ok(x) => x,
                        Err(bad) => return Err(refuse(call, $l, $v, bad)),
                    };
                )*
                let leaf = LeafBar::new(call.leaf);
                let out = Fn::call(self, ($($r,)*));
                drop(leaf);
                // The views go back before the result is made (a `make` may run JS), unless the
                // result may borrow them.
                if !<<F as FnOnce<($($p::Item<'static>,)*)>>::Output as IntoJs<'static>>::BORROWS {
                    lent.give_back();
                }
                rebind(out.into_js(call.ctx))
            }
        }

        impl<T: 'static, F, $($p,)*> TypedMethod<T, fn(&T, $($p,)*)> for F
        where
            F: Fn<(&'static T, $($p,)*)> + 'static,
            F: for<'a> Fn<(&'a T, $($p::Item<'a>,)*)>,
            for<'a> <F as FnOnce<(&'a T, $($p::Item<'a>,)*)>>::Output: IntoJs<'a>,
            $($p: Param,)*
        {
            const SIGNATURE: Signature = Signature {
                params: &[HOST_THIS, $($p::TYPE,)*],
                result: <<F as FnOnce<(&'static T, $($p::Item<'static>,)*)>>::Output as IntoJs<'static>>::TYPE,
                required: required(&[$($p::TYPE,)*]),
                flags: if <<F as FnOnce<(&'static T, $($p::Item<'static>,)*)>>::Output as IntoJs<'static>>::FALLIBLE { Signature::FALLIBLE } else { 0 },
                raw: core::ptr::null(),
            };

            #[inline(always)]
            #[allow(unused_mut, unused_variables)]
            fn invoke<'e>(&self, this: &T, call: &Call<'_, 'e>) -> Result<Value<'e>, Value<'e>> {
                let required = <Self as TypedMethod<T, fn(&T, $($p,)*)>>::SIGNATURE.required as usize;
                if call.args.len() < required {
                    return missing(call, required, <<F as FnOnce<(&'e T, $($p::Item<'e>,)*)>>::Output as IntoJs<'e>>::EMPTY);
                }
                let mut at = 0usize;
                $(
                    let ($v, $l) = source::<$p>(call, &mut at);
                    let mut $h = match $p::hold(call, $v, $l) {
                        Ok(h) => h,
                        Err(bad) => return Err(refuse(call, $l, $v, bad)),
                    };
                )*
                let mut lent = Lending::new(false $(|| $p::LENDS)*);
                $(
                    let $r = match $p::lend(&mut $h, call) {
                        Ok(x) => x,
                        Err(bad) => return Err(refuse(call, $l, $v, bad)),
                    };
                )*
                let leaf = LeafBar::new(call.leaf);
                let out = Fn::call(self, (this, $($r,)*));
                drop(leaf);
                // As a function's: the views go back first unless the result may borrow them.
                if !<<F as FnOnce<(&'static T, $($p::Item<'static>,)*)>>::Output as IntoJs<'static>>::BORROWS {
                    lent.give_back();
                }
                rebind(out.into_js(call.ctx))
            }
        }
    };
}

/// `typed!` for every arity up to the list's length: each step adds a parameter.
macro_rules! arities {
    ([$($done:tt)*];) => {};
    ([$($done:tt)*]; $raw:ident $p:ident $h:ident $r:ident $v:ident $l:ident, $($rest:tt)*) => {
        typed!($raw; $($done)* $p $h $r $v $l,);
        arities!([$($done)* $p $h $r $v $l,]; $($rest)*);
    };
}

typed!(raw0;);
arities!([];
    raw1 P1 h1 r1 v1 l1,
    raw2 P2 h2 r2 v2 l2,
    raw3 P3 h3 r3 v3 l3,
    raw4 P4 h4 r4 v4 l4,
    raw5 P5 h5 r5 v5 l5,
    raw6 P6 h6 r6 v6 l6,
    raw7 P7 h7 r7 v7 l7,
    raw8 P8 h8 r8 v8 l8,
    raw9 P9 h9 r9 v9 l9,
    raw10 P10 h10 r10 v10 l10,
    raw11 P11 h11 r11 v11 l11,
    raw12 P12 h12 r12 v12 l12,
    raw13 P13 h13 r13 v13 l13,
    raw14 P14 h14 r14 v14 l14,
    raw15 P15 h15 r15 v15 l15,
    raw16 P16 h16 r16 v16 l16,
);
