//! A Rust type as the value of a class of numbers (a class whose fields are `f64` / `i32`):
//! [`Struct`], a parameter and a result of typed functions.

use std::any::TypeId;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

use tsundere_core::host::{self, TypeDesc, TypeKind};

use crate::typed::{Bad, Call, Empty, FromJs, IntoJs, NoRaw, Param, number};
use crate::{Context, Exception, Name, Value};

/// The most fields a `Struct` has (a typed layout's: `tsundere_core::structs::MAX_FIELDS`).
const MAX_FIELDS: usize = 32;

/// A Rust type that is the value of a class of the program whose fields are these numbers: a
/// class that extends nothing and declares them `f64` / `i32` ("Typed fields" in the repository's
/// docs/language.md), the SDK's `Vec3 { x, y, z }`. Implemented by hand, it makes the type a
/// parameter and a result of typed functions:
///
/// - **a parameter** takes an object and reads its fields: an instance of the class (or an
///   object literal of the fields in their order) with no lookup; an array or a typed array by
///   its elements in the fields' order (the SDK's `Vec3Like` tuples); any other object by the
///   rule of the SDK's helpers, `v.x ?? v[0]` for each field, then ToNumber (a getter, a
///   `valueOf` runs). Anything else is a TypeError naming the struct.
/// - **a result** is an instance of the class when the host has named it in the function's
///   context ([`Context::struct_class`]: made as `new` makes one, its constructor not run, its
///   fields these numbers), and a plain object of the fields otherwise (the shape every object of
///   those fields shares), the class's too while its instances do not get the layout of its
///   fields (a property of a field's name up its prototype chain: "Class layouts" in
///   docs/objects.md).
///
/// ```
/// use tsundere_vm::{Engine, Struct};
///
/// #[derive(Clone, Copy, PartialEq, Debug)]
/// struct Vec3 {
///     x: f32,
///     y: f32,
///     z: f32,
/// }
///
/// impl Struct for Vec3 {
///     const NAME: &'static str = "Vec3";
///     const FIELDS: &'static [&'static str] = &["x", "y", "z"];
///     fn from_fields(f: &[f64]) -> Vec3 {
///         Vec3 { x: f[0] as f32, y: f[1] as f32, z: f[2] as f32 }
///     }
///     fn to_fields(&self, f: &mut [f64]) {
///         f.copy_from_slice(&[self.x as f64, self.y as f64, self.z as f64]);
///     }
/// }
///
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// let engine = Engine::new()?;
/// let ctx = engine.context();
/// let up = ctx.function("up", |v: Vec3| Vec3 { y: v.y + 1.0, ..v });
/// ctx.global().set(&ctx, "up", up)?;
/// // A tuple in, an object of the fields out (no class named in this context).
/// ctx.eval("globalThis.r = JSON.stringify(up([1, 2, 3]));", "app.js")?;
/// assert_eq!(ctx.global().get(&ctx, "r")?.to_string(&ctx)?, r#"{"x":1,"y":3,"z":3}"#);
/// let e = ctx.eval("up(5)", "app.js").unwrap_err();
/// assert_eq!(e.to_string(), "Uncaught TypeError: up: argument 1 is a number, not a Vec3");
/// # Ok(())
/// # }
/// ```
///
/// What a derive would write later is this impl: the name of the type (or of the class, given),
/// the fields in declaration order, and the two conversions of each field through `f64` (`as`
/// for the numbers of Rust). The class's constructor stays the host's to name.
pub trait Struct: Sized + 'static {
    /// The class's name, which a refusal names.
    const NAME: &'static str;
    /// The fields, in the order of the class's declaration (its slot order).
    const FIELDS: &'static [&'static str];
    /// The value of the fields' numbers, in `FIELDS`' order.
    fn from_fields(fields: &[f64]) -> Self;
    /// The fields' numbers, into `fields` (`FIELDS.len()` of them).
    fn to_fields(&self, fields: &mut [f64]);
}

thread_local! {
    /// The interned names of each struct type's fields (names are the process's: kept for good).
    static NAMES: RefCell<HashMap<TypeId, &'static [Name], BuildHasherDefault<TypeHasher>>> = RefCell::new(HashMap::default());
    /// The names last asked for, by the address and the length of the `FIELDS` they are of: a
    /// host that makes one struct type's values in a loop finds them with no hash. Fields of the
    /// same text have the same names, so two types whose `FIELDS` the compiler merged share them
    /// rightly.
    static LAST: Cell<(usize, usize, &'static [Name])> = const { Cell::new((0, 0, &[])) };
}

/// A `TypeId` is a hash already: its own word is the table's.
#[derive(Default)]
struct TypeHasher(u64);

impl Hasher for TypeHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = self.0.rotate_left(8) ^ b as u64;
        }
    }
    fn write_u64(&mut self, x: u64) {
        self.0 ^= x;
    }
    fn write_u128(&mut self, x: u128) {
        self.0 ^= x as u64 ^ (x >> 64) as u64;
    }
}

/// The names of `T`'s fields, interned once.
pub(crate) fn names<T: Struct>(ctx: &Context<'_>) -> &'static [Name] {
    let key = (T::FIELDS.as_ptr() as usize, T::FIELDS.len());
    if let Ok((at, len, names)) = LAST.try_with(Cell::get)
        && (at, len) == key
    {
        return names;
    }
    let id = TypeId::of::<T>();
    let names = match NAMES.with(|n| n.borrow().get(&id).copied()) {
        Some(names) => names,
        None => {
            assert!(T::FIELDS.len() <= MAX_FIELDS, "a struct of more than {MAX_FIELDS} fields: {}", T::NAME);
            let names: &'static [Name] = T::FIELDS.iter().map(|f| ctx.name(f)).collect::<Vec<_>>().leak();
            NAMES.with(|n| n.borrow_mut().insert(id, names));
            names
        }
    };
    let _ = LAST.try_with(|l| l.set((key.0, key.1, names)));
    names
}

/// The core's names of the fields.
fn core_names(names: &[Name]) -> &[tsundere_core::native::Name] {
    // SAFETY: a `Name` is the core's name (`repr(transparent)`).
    unsafe { &*(names as *const [Name] as *const [tsundere_core::native::Name]) }
}

/// Reads a struct parameter (the rules of `Struct`).
pub(crate) fn read<'e, T: Struct>(ctx: &Context<'e>, v: &Value<'e>) -> Result<T, Bad<'e>> {
    let names = names::<T>(ctx);
    let mut buf = [f64::NAN; MAX_FIELDS];
    let fields = &mut buf[..names.len()];
    if !v.is_object() || v.is_function() {
        return Err(Bad::NotA(T::NAME));
    }
    if host::numbers_of(v.handle(), core_names(names), fields) {
        return Ok(T::from_fields(fields));
    }
    let threw = |e: Exception<'e>| Bad::Threw(e.into_value());
    if v.is_array() || v.typed_array_kind().is_some() {
        // An element that is not there is undefined: NaN.
        fields.fill(f64::NAN);
        v.read_numbers(ctx, fields).map_err(threw)?;
        return Ok(T::from_fields(fields));
    }
    for (i, name) in names.iter().enumerate() {
        let x = v.get(ctx, *name).map_err(threw)?;
        let x = if x.is_undefined() || x.is_null() { v.get(ctx, i as u32).map_err(threw)? } else { x };
        fields[i] = number(ctx, &x)?;
    }
    Ok(T::from_fields(fields))
}

/// Makes a struct result (the rules of `Struct`).
#[inline]
pub(crate) fn make<'e, T: Struct>(ctx: &Context<'e>, t: &T) -> Result<Value<'e>, Value<'e>> {
    // The fields of a vector or a matrix in a buffer of their size.
    let mut small = [0.0; 16];
    let mut big;
    let n = T::FIELDS.len();
    let fields: &mut [f64] = if n <= small.len() {
        &mut small[..n]
    } else {
        big = [0.0; MAX_FIELDS];
        assert!(n <= MAX_FIELDS, "a struct of more than {MAX_FIELDS} fields: {}", T::NAME);
        &mut big[..n]
    };
    t.to_fields(fields);
    if let Some(maker) = ctx.struct_maker::<T>(n) {
        // SAFETY: the maker of this context's class, found for these fields (`struct_maker`).
        // None: an ordinary class whose instances no longer get the layout of its fields.
        if let Some(made) = ctx.made(|| unsafe { host::new_struct_in(maker, fields) }) {
            return Ok(Value::new(made));
        }
    }
    let names = names::<T>(ctx);
    if let Some(literal) = ctx.struct_literal::<T>(core_names(names)) {
        // SAFETY: the literal of this context, made while it lives (`struct_literal`).
        return Ok(Value::new(ctx.made(|| unsafe { host::object_in(literal, fields.iter().map(|x| tsundere_core::native::Handle::number(*x))) })));
    }
    ctx.object_of(names.iter().zip(fields.iter()).map(|(k, x)| (*k, Value::from(*x)))).map_err(Exception::into_value)
}

impl<T: Struct> Param for T {
    type Item<'a> = T;
    type Hold<'e> = Option<T>;
    type Raw = NoRaw;
    const TYPE: TypeDesc = TypeDesc { kind: TypeKind::Struct, elem: T::FIELDS.len() as u8, flags: 0 };
    const RAW: bool = false;
    #[inline]
    fn hold<'e>(call: &Call<'_, 'e>, v: &Value<'e>, _: usize) -> Result<Option<T>, Bad<'e>> {
        read::<T>(call.ctx, v).map(Some)
    }
    #[inline]
    fn lend<'a, 'e: 'a>(hold: &'a mut Option<T>, _: &'a Call<'a, 'e>) -> Result<T, Bad<'e>> {
        Ok(hold.take().expect("a parameter lent once"))
    }
    fn from_raw(raw: NoRaw) -> T {
        match raw {}
    }
}

impl<'e, T: Struct> FromJs<'e> for T {
    fn from_js(ctx: &Context<'e>, v: &Value<'e>) -> Result<T, Bad<'e>> {
        read::<T>(ctx, v)
    }
}

impl<'a, T: Struct> IntoJs<'a> for T {
    const TYPE: TypeDesc = TypeDesc { kind: TypeKind::Struct, elem: T::FIELDS.len() as u8, flags: 0 };
    const EMPTY: Empty = Empty::Undefined;
    const FALLIBLE: bool = false;
    const RAW: bool = false;
    const BORROWS: bool = false;
    type Raw = NoRaw;
    fn into_js(self, ctx: &Context<'a>) -> Result<Value<'a>, Value<'a>> {
        make(ctx, &self)
    }
    fn into_raw(self, _: &Context<'a>) -> Result<NoRaw, Value<'a>> {
        unreachable!("a result of no raw form")
    }
}
