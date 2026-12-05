//! Lists as typed functions' parameters and results, both ways: a typed array's elements copied
//! into a `Vec<T>` (the parameter that mirrors the `Vec<T>` result, a new typed array), and a plain
//! JS array as a [`List`], each element converted by its type's rule.
//!
//! `Vec<f32>` is a `Float32Array` both ways: a parameter takes one (as `&[f32]` does) and copies its
//! elements, lending nothing; a result is a new one. `List<f32>` is a plain array both ways: a
//! parameter takes any array-like and converts each element, a result is a new `Array` of numbers.

use core::ops::{Deref, DerefMut};
use tsundere_core::host::{self, TypeDesc, TypeKind};
use tsundere_core::number::to_int32;

use crate::typed::{Bad, Call, Elem, Empty, FromJs, IntoJs, NoRaw, Param, THIS_PLACE, kind_word, text};
use crate::{Context, ErrorKind, Exception, Value};

// ---------------------------------------------------------------------------------------------
// A typed array's elements, copied

/// `Vec<T>`: the elements of a typed array of `T`, taken by `&[T]`'s rule (a `Float32Array` for
/// `f32`; for `u8` a `Uint8Array`, a `Uint8ClampedArray` or an `ArrayBuffer`) and copied when the
/// arguments are converted. Nothing is lent: the closure may run JS, and what JS does to the
/// buffer meanwhile the copy does not see. The elements need no alignment.
impl<T: Elem> Param for Vec<T> {
    type Item<'a> = Vec<T>;
    type Hold<'e> = Option<Vec<T>>;
    type Raw = NoRaw;
    // A typed array of `T` in, as for a view: the signature does not tell the copy from the view.
    const TYPE: TypeDesc = TypeDesc { kind: TypeKind::View, elem: T::KIND as u8, flags: 0 };
    const RAW: bool = false;
    #[inline]
    fn hold<'e>(_: &Call<'_, 'e>, v: &Value<'e>, _: usize) -> Result<Option<Vec<T>>, Bad<'e>> {
        copied::<T>(v).map(Some)
    }
    #[inline]
    fn lend<'a, 'e: 'a>(hold: &'a mut Option<Vec<T>>, _: &'a Call<'a, 'e>) -> Result<Vec<T>, Bad<'e>> {
        Ok(hold.take().expect("a parameter lent once"))
    }
    fn from_raw(raw: NoRaw) -> Vec<T> {
        match raw {}
    }
}

/// The elements of a typed array of `T` (or of what else `T` takes), copied.
fn copied<'e, T: Elem>(v: &Value<'e>) -> Result<Vec<T>, Bad<'e>> {
    let h = v.handle();
    let (p, bytes) = match crate::shared::typed_array_data(h) {
        Some((kind, p, bytes)) if kind == T::KIND || Some(kind) == T::ALSO => (p, bytes),
        None if T::BUFFER => crate::shared::array_buffer_data(h).ok_or(Bad::Not(T::WHAT))?,
        _ => return Err(Bad::Not(T::WHAT)),
    };
    let n = bytes / size_of::<T>();
    let mut out = Vec::<T>::with_capacity(n);
    if n > 0 {
        // SAFETY: `n` elements of a live buffer (the caller's frame holds the array, and the
        // buffer never moves or shrinks), copied as bytes into room for them: any bits are a
        // number of `T`'s, and the source needs no alignment. No view of the buffer is lent to
        // alias them: the call came from JS, which a lent view bars.
        unsafe {
            core::ptr::copy_nonoverlapping(p as *const u8, out.as_mut_ptr() as *mut u8, n * size_of::<T>());
            out.set_len(n);
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------------------------
// A plain array

/// A plain JS array as a typed function's parameter or result, its elements converted one by one
/// by `T`'s own rule (the crate's table, "Typed functions"): where `Vec<f32>` is a
/// `Float32Array` both ways, `List<f32>` is an `Array` both ways.
///
/// - **A parameter** takes any array-like object: an array (its elements read where they are, a
///   number with no value made), a typed array (its numbers at once), any other object with a
///   `length` (that, then each index). Each element converts by `T`'s rule ([`ListItem`]: the
///   numbers, `bool`, `String`, [`Value`], an `Option` of one), in order, when the arguments are
///   converted, and the list is the host's own: reading a hole (the prototype), an array-like's
///   index or an element's conversion (an object's `valueOf`) may run JS, as any argument's
///   conversion may. A value that is no object is a TypeError, and so is an element `T` refuses
///   (`sum: element 2 of argument 1 is a symbol, not a number`).
/// - **A result** is a new array of the elements, each made by `T`'s rule as a result
///   ([`IntoJs`]): numbers, booleans, text, values, `None` as null.
///
/// ```
/// use tsundere_vm::{Engine, List};
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// let engine = Engine::new()?;
/// let ctx = engine.context();
/// let g = ctx.global();
/// g.set(&ctx, "total", ctx.function("total", |xs: List<f64>| xs.iter().sum::<f64>()))?;
/// g.set(&ctx, "words", ctx.function("words", |s: &str| List(s.split(' ').map(str::to_owned).collect())))?;
/// ctx.eval("globalThis.r = [total([1, '2', { valueOf() { return 3 } }]), words('a b').join('+'), Array.isArray(words(''))].join(' ');", "app.js")?;
/// assert_eq!(g.get(&ctx, "r")?.to_string(&ctx)?, "6 a+b true");
/// # Ok(())
/// # }
/// ```
#[derive(Clone, PartialEq, Debug)]
pub struct List<T>(pub Vec<T>);

impl<T> Default for List<T> {
    fn default() -> List<T> {
        List(Vec::new())
    }
}

impl<T> Deref for List<T> {
    type Target = Vec<T>;
    fn deref(&self) -> &Vec<T> {
        &self.0
    }
}

impl<T> DerefMut for List<T> {
    fn deref_mut(&mut self) -> &mut Vec<T> {
        &mut self.0
    }
}

impl<T> From<Vec<T>> for List<T> {
    fn from(items: Vec<T>) -> List<T> {
        List(items)
    }
}

impl<T> FromIterator<T> for List<T> {
    fn from_iter<I: IntoIterator<Item = T>>(items: I) -> List<T> {
        List(items.into_iter().collect())
    }
}

/// A type a [`List`] parameter's elements have: the numbers, `bool`, `String`, [`Value`] and an
/// `Option` of one, each element converted by the type's own rule as a parameter and owned.
pub trait ListItem {
    /// An element as the closure gets it (`f64`, `Value<'a>`).
    #[doc(hidden)]
    type Item<'a>;
    /// Whether an element that is a number converts by `from_number`, with no value made.
    #[doc(hidden)]
    const NUMBER: bool = false;
    /// An element that is a number, by the type's rule (a `NUMBER` type's).
    #[doc(hidden)]
    fn from_number<'e>(x: f64) -> Self::Item<'e> {
        let _ = x;
        unreachable!("a list's element converted as a number by a type that has no such rule")
    }
    /// Any element, by the type's rule (JS may run: an object's `valueOf` or `toString`).
    #[doc(hidden)]
    fn convert<'e>(ctx: &Context<'e>, v: &Value<'e>) -> Result<Self::Item<'e>, Bad<'e>>;
    /// An element held for the call, as the closure gets it.
    #[doc(hidden)]
    fn shorten<'a, 'e: 'a>(x: Self::Item<'e>) -> Self::Item<'a>;
}

/// A number type or `bool`: a number element by the rule on the number itself, any other by the
/// parameter's rule (`FromJs`, the same conversion).
macro_rules! list_number {
    ($($t:ty => |$x:ident| $of:expr),* $(,)?) => {$(
        impl ListItem for $t {
            type Item<'a> = $t;
            const NUMBER: bool = true;
            #[inline(always)]
            fn from_number<'e>($x: f64) -> Self::Item<'e> {
                $of
            }
            #[inline]
            fn convert<'e>(ctx: &Context<'e>, v: &Value<'e>) -> Result<$t, Bad<'e>> {
                <$t as FromJs<'e>>::from_js(ctx, v)
            }
            #[inline(always)]
            fn shorten<'a, 'e: 'a>(x: $t) -> $t {
                x
            }
        }
    )*};
}

list_number! {
    f64 => |x| x,
    f32 => |x| x as f32,
    i32 => |x| to_int32(x),
    u32 => |x| to_int32(x) as u32,
    i16 => |x| to_int32(x) as i16,
    u16 => |x| to_int32(x) as u16,
    i8 => |x| to_int32(x) as i8,
    u8 => |x| to_int32(x) as u8,
    i64 => |x| x as i64,
    u64 => |x| x as u64,
    // ToBoolean of a number: false for 0, -0 and NaN.
    bool => |x| x != 0.0 && !x.is_nan(),
}

impl ListItem for String {
    type Item<'a> = String;
    #[inline]
    fn convert<'e>(ctx: &Context<'e>, v: &Value<'e>) -> Result<String, Bad<'e>> {
        text(ctx, v)
    }
    #[inline(always)]
    fn shorten<'a, 'e: 'a>(x: String) -> String {
        x
    }
}

impl ListItem for Value<'_> {
    type Item<'a> = Value<'a>;
    const NUMBER: bool = true;
    #[inline(always)]
    fn from_number<'e>(x: f64) -> Value<'e> {
        Value::from(x)
    }
    #[inline(always)]
    fn convert<'e>(_: &Context<'e>, v: &Value<'e>) -> Result<Value<'e>, Bad<'e>> {
        Ok(v.clone())
    }
    #[inline(always)]
    fn shorten<'a, 'e: 'a>(x: Value<'e>) -> Value<'a> {
        x
    }
}

/// `None` for undefined and null (a hole reads undefined), `T`'s rule otherwise.
impl<T: ListItem> ListItem for Option<T> {
    type Item<'a> = Option<T::Item<'a>>;
    const NUMBER: bool = T::NUMBER;
    #[inline(always)]
    fn from_number<'e>(x: f64) -> Option<T::Item<'e>> {
        Some(T::from_number(x))
    }
    #[inline]
    fn convert<'e>(ctx: &Context<'e>, v: &Value<'e>) -> Result<Option<T::Item<'e>>, Bad<'e>> {
        if v.is_undefined() || v.is_null() {
            return Ok(None);
        }
        T::convert(ctx, v).map(Some)
    }
    #[inline(always)]
    fn shorten<'a, 'e: 'a>(x: Option<T::Item<'e>>) -> Option<T::Item<'a>> {
        x.map(|x| T::shorten(x))
    }
}

impl<T: ListItem> Param for List<T> {
    type Item<'a> = List<T::Item<'a>>;
    type Hold<'e> = Vec<T::Item<'e>>;
    type Raw = NoRaw;
    // Any value in, as a `Value`'s (what it takes and how it converts are the host's).
    const TYPE: TypeDesc = TypeDesc::of(TypeKind::Value);
    const RAW: bool = false;
    #[inline]
    fn hold<'e>(call: &Call<'_, 'e>, v: &Value<'e>, at: usize) -> Result<Vec<T::Item<'e>>, Bad<'e>> {
        list_of::<T>(call, v, at)
    }
    #[inline]
    fn lend<'a, 'e: 'a>(hold: &'a mut Vec<T::Item<'e>>, _: &'a Call<'a, 'e>) -> Result<List<T::Item<'a>>, Bad<'e>> {
        // The vector itself, its elements' lifetime the call's (in place: the same layout).
        Ok(List(core::mem::take(hold).into_iter().map(|x| T::shorten(x)).collect()))
    }
    fn from_raw(raw: NoRaw) -> List<T::Item<'static>> {
        match raw {}
    }
}

/// The elements of an array-like object as `T`s, in order: an array's where they are, a typed
/// array's numbers at once, any other object's `length` and indices (what `Array.from` reads with
/// no iterator). Reading a hole, an array-like's index or an element's conversion may run JS;
/// what it throws is thrown on.
fn list_of<'e, T: ListItem>(call: &Call<'_, 'e>, v: &Value<'e>, at: usize) -> Result<Vec<T::Item<'e>>, Bad<'e>> {
    if !v.is_object() {
        return Err(Bad::Not("an array"));
    }
    let ctx = call.ctx;
    let threw = |e: Exception<'e>| Bad::Threw(e.into_value());
    if let Some(n) = v.array_len() {
        let mut out = Vec::with_capacity(n as usize);
        for i in 0..n {
            // An element that is there with no context entered; a hole, or an index past a length
            // a conversion shortened, as JS reads it.
            let e = match host::array_element(v.handle(), i) {
                Some(e) => e,
                None => v.get(ctx, i).map_err(threw)?.into_handle(),
            };
            out.push(match e.as_f64() {
                Some(x) if T::NUMBER => T::from_number(x),
                _ => element::<T>(call, at, i, &Value::new(e))?,
            });
        }
        return Ok(out);
    }
    if T::NUMBER
        && let Some((kind, _, bytes)) = crate::shared::typed_array_data(v.handle()).filter(|(k, _, _)| !k.is_bigint())
    {
        let mut xs = vec![0.0; bytes / kind.size()];
        v.read_numbers(ctx, &mut xs).map_err(threw)?;
        return Ok(xs.into_iter().map(|x| T::from_number(x)).collect());
    }
    let elements = v.elements(ctx).map_err(threw)?;
    elements.iter().enumerate().map(|(i, e)| element::<T>(call, at, i as u32, e)).collect()
}

/// Element `i` of the list at place `at`, converted.
#[inline]
fn element<'e, T: ListItem>(call: &Call<'_, 'e>, at: usize, i: u32, e: &Value<'e>) -> Result<T::Item<'e>, Bad<'e>> {
    T::convert(call.ctx, e).map_err(|bad| refused(call, at, i, e, bad))
}

/// The TypeError of an element the list's type refused, naming the function, the element and the
/// argument (or what the conversion threw, as it is).
#[cold]
#[inline(never)]
fn refused<'e>(call: &Call<'_, 'e>, at: usize, i: u32, e: &Value<'e>, bad: Bad<'e>) -> Bad<'e> {
    let what = match bad {
        Bad::Not(what) => what.to_string(),
        Bad::NotA(what) => format!("a {what}"),
        other => return other,
    };
    let place = if at == THIS_PLACE { "this".to_string() } else { format!("argument {}", at + 1) };
    let message = format!("{}: element {i} of {place} is {}, not {what}", call.name, kind_word(e));
    Bad::Threw(call.ctx.error(ErrorKind::Type, &message))
}

/// A new array of the elements, each made by `T`'s rule as a result.
impl<'a, T: IntoJs<'a>> IntoJs<'a> for List<T> {
    // A value made in the call's context: an array of any length.
    const TYPE: TypeDesc = TypeDesc::of(TypeKind::Made);
    const EMPTY: Empty = Empty::Undefined;
    const FALLIBLE: bool = T::FALLIBLE;
    const RAW: bool = false;
    const BORROWS: bool = T::BORROWS;
    type Raw = NoRaw;
    fn into_js(self, ctx: &Context<'a>) -> Result<Value<'a>, Value<'a>> {
        let mut items = Vec::with_capacity(self.0.len());
        for x in self.0 {
            items.push(x.into_js(ctx)?.into_handle());
        }
        Ok(Value::new(ctx.enter(false, |cx| cx.array(items))))
    }
    fn into_raw(self, _: &Context<'a>) -> Result<NoRaw, Value<'a>> {
        unreachable!("a result of no raw form")
    }
}
