//! A JS value as the host holds it: [`Value`].

use core::cell::Cell;
use core::marker::PhantomData;
use tsundere_core::host;
use tsundere_core::native::{Handle, Throw};

use crate::engine::Inner;
use crate::{Class, Context, Exception};

/// A JS value the host owns: a number, a string, an object, a function, ... An owned reference
/// in the engine's counts: `clone` is one more, dropping it one less, and the value lives while
/// any owner (the host or JS) has it.
///
/// A `Value` is tied by its lifetime to the [`Engine`](crate::Engine) it is a value of: it cannot
/// outlive it, and the engine cannot be dropped while it exists. It cannot leave the engine's
/// thread (`!Send`, `!Sync`). Values are one heap's: a value of one
/// [`Context`] can be used in another.
///
/// What a value is and what it holds is read without a context ([`type_of`](Value::type_of),
/// [`as_number`](Value::as_number), [`downcast`](Value::downcast), ...): that runs no JS. What can
/// run JS (a getter, a conversion's `toString`, a call) takes the context it runs in, and fails
/// with the [`Exception`] JS threw.
///
/// ```
/// # use tsundere_vm::{Engine, Value};
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// let engine = Engine::new()?;
/// let ctx = engine.context();
/// let point = ctx.object();
/// point.set(&ctx, "x", 3)?;
/// point.set(&ctx, "label", ctx.string("A")?)?;
/// assert_eq!(point.get(&ctx, "x")?.as_number(), Some(3.0));
/// assert!(point.has(&ctx, "label")? && !point.has(&ctx, "y")?);
/// let keys: Vec<String> = point.keys(&ctx).iter().map(|k| k.to_string(&ctx)).collect::<Result<_, _>>()?;
/// assert_eq!(keys, ["x", "label"]);
/// assert_eq!(Value::from(1.5).to_string(&ctx)?, "1.5");
/// # Ok(())
/// # }
/// ```
#[repr(transparent)]
pub struct Value<'e> {
    h: Handle,
    _engine: PhantomData<&'e Inner>,
}

// A value is the core's handle with a lifetime: a slice of handles is a slice of values.
const _: () = assert!(size_of::<Value>() == size_of::<Handle>());

/// Dropping a value releases its count, in the engine's heap: the drop is a use of `'e`. Without
/// a `Drop` of its own the drop checker would see only the handle's (which names no lifetime)
/// and let a value be dropped after its engine: a release into a freed heap.
impl Drop for Value<'_> {
    fn drop(&mut self) {
        // The handle's own drop releases the count.
    }
}

impl Clone for Value<'_> {
    fn clone(&self) -> Self {
        Value { h: self.h.clone(), _engine: PhantomData }
    }
}

impl core::fmt::Debug for Value<'_> {
    /// The value as the engine shows it for debugging; no JS runs.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::fmt::Debug::fmt(&self.h, f)
    }
}

impl Default for Value<'_> {
    /// `undefined`.
    fn default() -> Self {
        Value::undefined()
    }
}

impl From<bool> for Value<'_> {
    fn from(b: bool) -> Self {
        Value::new(Handle::bool(b))
    }
}

impl From<f64> for Value<'_> {
    fn from(x: f64) -> Self {
        Value::new(Handle::number(x))
    }
}

impl From<i32> for Value<'_> {
    fn from(i: i32) -> Self {
        Value::new(Handle::int(i))
    }
}

impl<'e> From<&Value<'e>> for Value<'e> {
    /// One more owner of the same value.
    fn from(v: &Value<'e>) -> Self {
        v.clone()
    }
}

/// What a value is: `typeof`, with `null` apart from the objects.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Type {
    /// `undefined`
    Undefined,
    /// `null`
    Null,
    /// `true` or `false`
    Boolean,
    /// A number (an int32 or a double: the engine's forms of one type)
    Number,
    /// A string
    String,
    /// A symbol
    Symbol,
    /// An object that is not a function (an array, an error, a host object, ...).
    Object,
    /// A function: a JS one, a native one, a bound one, a class.
    Function,
}

impl<'e> Value<'e> {
    pub(crate) fn new(h: Handle) -> Value<'e> {
        Value { h, _engine: PhantomData }
    }

    pub(crate) fn handle(&self) -> &Handle {
        &self.h
    }

    pub(crate) fn into_handle(self) -> Handle {
        let v = core::mem::ManuallyDrop::new(self);
        // SAFETY: the handle is moved out once, and `v` is never dropped.
        unsafe { core::ptr::read(&v.h) }
    }

    /// A value word the VM lends for a call, seen as a value.
    ///
    /// # Safety
    ///
    /// `*bits` is the word of a live value (not the exception word) that stays alive for `'a`.
    pub(crate) unsafe fn borrow_bits<'a>(bits: &'a u64) -> &'a Value<'e> {
        // SAFETY: the caller's promise; a value is its handle (`repr(transparent)`).
        unsafe { &*(host::borrow(bits) as *const Handle as *const Value<'e>) }
    }

    /// Words the VM lends for a call, seen as values (`borrow_bits` of each).
    ///
    /// # Safety
    ///
    /// As `borrow_bits`; `argv` points at `argc` words, or `argc` is 0.
    pub(crate) unsafe fn borrow_all<'a>(argv: *const u64, argc: i32) -> &'a [Value<'e>] {
        if argc <= 0 || argv.is_null() {
            return &[];
        }
        // SAFETY: the caller's promise; a value is its word (`Handle`'s layout, `repr(transparent)`).
        unsafe { core::slice::from_raw_parts(argv as *const Value<'e>, argc as usize) }
    }

    /// Values as the handles they are.
    pub(crate) fn handles<'a>(values: &'a [Value<'e>]) -> &'a [Handle] {
        // SAFETY: `Value` is `repr(transparent)` over `Handle` (the lifetime is a marker).
        unsafe { core::slice::from_raw_parts(values.as_ptr() as *const Handle, values.len()) }
    }

    /// `undefined`.
    pub const fn undefined() -> Value<'e> {
        Value { h: Handle::undefined(), _engine: PhantomData }
    }

    /// `null`.
    pub const fn null() -> Value<'e> {
        Value { h: Handle::null(), _engine: PhantomData }
    }

    // --- what it is (no JS runs)

    /// What the value is (`typeof`, with `null` apart).
    pub fn type_of(&self) -> Type {
        let h = &self.h;
        if h.is_undefined() {
            Type::Undefined
        } else if h.is_null() {
            Type::Null
        } else if h.is_bool() {
            Type::Boolean
        } else if h.is_number() {
            Type::Number
        } else if h.is_string() {
            Type::String
        } else if h.is_symbol() {
            Type::Symbol
        } else if h.is_callable() {
            Type::Function
        } else {
            Type::Object
        }
    }

    /// Whether the value is `undefined`.
    pub fn is_undefined(&self) -> bool {
        self.h.is_undefined()
    }

    /// Whether the value is `null`.
    pub fn is_null(&self) -> bool {
        self.h.is_null()
    }

    /// Whether the value is a number.
    pub fn is_number(&self) -> bool {
        self.h.is_number()
    }

    /// Whether the value is a string.
    pub fn is_string(&self) -> bool {
        self.h.is_string()
    }

    /// An object of any kind: a plain one, an array, a function, an error, a host object.
    pub fn is_object(&self) -> bool {
        self.h.is_object()
    }

    /// Whether the value is an array (JS's `Array.isArray`, but for a proxy).
    pub fn is_array(&self) -> bool {
        self.h.is_array()
    }

    /// A function `call` accepts (JS's IsCallable).
    pub fn is_function(&self) -> bool {
        self.h.is_callable()
    }

    /// An error object: what an error constructor makes and what the engine throws.
    pub fn is_error(&self) -> bool {
        self.h.is_error()
    }

    /// The number, when the value is one (no conversion: [`to_number`](Value::to_number)
    /// converts).
    pub fn as_number(&self) -> Option<f64> {
        self.h.as_f64()
    }

    /// The boolean, when the value is one.
    pub fn as_bool(&self) -> Option<bool> {
        self.h.as_bool()
    }

    /// ToBoolean: whether JS takes the value for true (`if (v)`). Never runs JS.
    pub fn to_bool(&self) -> bool {
        self.h.to_boolean()
    }

    /// `self === other`: numbers by value (NaN unequal to itself), strings by their text,
    /// anything else by identity.
    pub fn strict_equals(&self, other: &Value<'_>) -> bool {
        self.h.strict_equals(&other.h)
    }

    /// The identity of an object, `None` for a primitive: the same number for the same object
    /// while it lives, whichever value holds it (a key for a host's map of objects). An object
    /// freed may give its number to a new one.
    pub fn identity(&self) -> Option<usize> {
        let p = host::identity(&self.h);
        (!p.is_null()).then_some(p as usize)
    }

    // --- conversions (may run JS)

    /// ToString, as Rust text (a lone surrogate becomes U+FFFD). An object converts through
    /// its `toString`, which runs JS and may throw; a symbol throws a TypeError.
    pub fn to_string(&self, ctx: &Context<'e>) -> Result<String, Exception<'e>> {
        ctx.attempt(self.is_object(), |cx| cx.to_rust_string(&self.h))
    }

    /// ToNumber. A number is itself with no context entered; an object converts through its
    /// `valueOf`, which runs JS and may throw.
    pub fn to_number(&self, ctx: &Context<'e>) -> Result<f64, Exception<'e>> {
        if let Some(x) = self.h.as_f64() {
            return Ok(x);
        }
        ctx.attempt(self.is_object(), |cx| cx.to_number(&self.h))
    }

    // --- properties

    /// `self[key]`: a property, an array's element, a string's unit. A getter runs; undefined
    /// and null have no properties (a TypeError, as in JS).
    pub fn get(&self, ctx: &Context<'e>, key: impl Key) -> Result<Value<'e>, Exception<'e>> {
        ctx.attempt(true, |cx| match key.key() {
            KeyRef::Name(n) => cx.get(&self.h, n),
            KeyRef::Int(i) => match index(i) {
                Some(i) => cx.get_index(&self.h, i),
                None => cx.get_key(&self.h, &Handle::integer(i)),
            },
            KeyRef::Value(k) => cx.get_key(&self.h, k),
        })
        .map(Value::new)
    }

    /// `self[key] = value`, as an assignment in strict code: a setter runs, a write JS refuses
    /// (a frozen object, a primitive) is a TypeError.
    pub fn set(&self, ctx: &Context<'e>, key: impl Key, value: impl Into<Value<'e>>) -> Result<(), Exception<'e>> {
        let v = value.into();
        ctx.attempt(true, |cx| match key.key() {
            KeyRef::Name(n) => cx.set(&self.h, n, &v.h),
            KeyRef::Int(i) => match index(i) {
                Some(i) => cx.set_index(&self.h, i, &v.h),
                None => cx.set_key(&self.h, &Handle::integer(i), &v.h),
            },
            KeyRef::Value(k) => cx.set_key(&self.h, k, &v.h),
        })
    }

    /// `key in self`: an own property or one of the prototype chain. A TypeError when `self` is
    /// no object, as in JS.
    pub fn has(&self, ctx: &Context<'e>, key: impl Key) -> Result<bool, Exception<'e>> {
        ctx.attempt(true, |cx| match key.key() {
            KeyRef::Name(n) => crate::shared::has(cx, &self.h, n),
            KeyRef::Int(i) => cx.has_property(&self.h, &Handle::integer(i)),
            KeyRef::Value(k) => cx.has_property(&self.h, k),
        })
    }

    /// `delete self[key]`, as `Reflect.deleteProperty`: false when the property is there and
    /// cannot be deleted, true once it is gone. An array's elements and `length` cannot be
    /// deleted here (a TypeError): the engine has no holes in its arrays.
    pub fn delete(&self, ctx: &Context<'e>, key: impl Key) -> Result<bool, Exception<'e>> {
        ctx.attempt(true, |cx| {
            let key = match key.key() {
                KeyRef::Name(n) => cx.string(n)?,
                KeyRef::Int(i) => Handle::integer(i),
                KeyRef::Value(k) => k.clone(),
            };
            if self.h.is_array() && array_place(cx, &key)? {
                return Err(cx.type_error("Cannot delete an array's element or length: the engine's arrays have no holes"));
            }
            if !self.h.is_object() {
                return Err(cx.type_error("Cannot delete a property of a value that is no object"));
            }
            cx.delete_property(&self.h, &key)
        })
    }

    /// Defines `self[name]` as an accessor property with these functions (`None`: no getter, or
    /// no setter), enumerable and configurable: a property a native function computes on each
    /// read (`device.platform`). A TypeError when `self` is no object or refuses it (frozen).
    pub fn define_accessor(&self, ctx: &Context<'e>, name: &str, get: Option<&Value<'e>>, set: Option<&Value<'e>>) -> Result<(), Exception<'e>> {
        ctx.attempt(false, |cx| {
            if !self.h.is_object() {
                return Err(cx.type_error("Object.defineProperty called on non-object"));
            }
            let key = cx.string(name)?;
            crate::shared::define_accessor(cx, &self.h, &key, get.map(|g| &g.h), set.map(|s| &s.h), true).map(drop)
        })
    }

    /// The object's own enumerable string keys, in JS's order (`Object.keys`); none for a
    /// primitive but a string (its indices). No JS runs.
    pub fn keys(&self, ctx: &Context<'e>) -> Vec<Value<'e>> {
        ctx.enter(false, |cx| cx.own_keys(&self.h)).into_iter().map(Value::new).collect()
    }

    // --- functions

    /// `self.call(this, ...args)`: runs the function (JS or native) to its end. A TypeError when
    /// `self` is not a function.
    pub fn call(&self, ctx: &Context<'e>, this: &Value<'e>, args: &[Value<'e>]) -> Result<Value<'e>, Exception<'e>> {
        ctx.attempt(true, |cx| cx.call(&self.h, &this.h, Value::handles(args))).map(Value::new)
    }

    /// `new self(...args)`. A TypeError when `self` is not a constructor.
    pub fn construct(&self, ctx: &Context<'e>, args: &[Value<'e>]) -> Result<Value<'e>, Exception<'e>> {
        ctx.attempt(true, |cx| cx.construct(&self.h, Value::handles(args), &self.h)).map(Value::new)
    }

    // --- host objects

    /// The Rust value an instance of `class` carries ([`Class::wrap`]); `None` for any other
    /// value. Borrowed from this value, which keeps the object (and so the Rust value) alive.
    ///
    /// The access is shared, as through an `Rc`: JS and the host may hold the object any number
    /// of times, so a host value that changes keeps its state in a `Cell` or a `RefCell`.
    pub fn downcast<T: 'static>(&self, class: impl Into<Class<T>>) -> Option<&T> {
        let class = class.into();
        let data = host::data(&self.h)?;
        // SAFETY: the object is alive while `self` is borrowed; the shared reference to its data
        // is used only to copy out the class and the pointer (the Rust value is behind that
        // pointer, in a box of its own, which no reference to the record covers).
        let p = unsafe { (*data).downcast_ref::<crate::class::Host<T>>() }.filter(|h| h.class == class.id()).map(|h| h.value)?;
        // SAFETY: the box lives as long as the object, and nothing makes a `&mut` to it (the
        // engine only drops it, when the object is freed, which cannot happen while `self`
        // holds it).
        Some(unsafe { &*p })
    }

    // --- bytes

    /// The element kind of a typed array; `None` for any other value.
    pub fn typed_array_kind(&self) -> Option<TypedArrayKind> {
        crate::shared::typed_array_data(&self.h).map(|(k, _, _)| k)
    }

    fn bytes_place(&self) -> Option<(*mut u8, usize)> {
        if let Some((_, p, n)) = crate::shared::typed_array_data(&self.h) {
            return Some((p, n));
        }
        crate::shared::array_buffer_data(&self.h).map(|(p, n)| (if n == 0 { core::ptr::NonNull::<u8>::dangling().as_ptr() } else { p }, n))
    }

    /// Lends the bytes of an ArrayBuffer, or of a typed array (its elements' bytes, in the
    /// machine's byte order), to `f`; `None` for any other value.
    ///
    /// No JS may run while they are lent, since JS could write them: an operation of the engine
    /// that can run JS panics when `f` asks for one (making values does not). Views nest; a
    /// mutable one ([`with_bytes_mut`](Value::with_bytes_mut)) cannot be taken inside (that
    /// panics, as a `RefCell` does).
    pub fn with_bytes<R>(&self, f: impl FnOnce(&[u8]) -> R) -> Option<R> {
        let (p, n) = self.bytes_place()?;
        let _view = View::shared();
        // SAFETY: the buffer lives while `self` holds it and never moves or shrinks; while the
        // view is out no JS runs (`View`) and no mutable view exists.
        Some(f(unsafe { core::slice::from_raw_parts(p, n) }))
    }

    /// [`with_bytes`](Value::with_bytes), mutably. No other view may be out (that panics), and
    /// none can be taken inside `f`.
    pub fn with_bytes_mut<R>(&self, f: impl FnOnce(&mut [u8]) -> R) -> Option<R> {
        let (p, n) = self.bytes_place()?;
        let _view = View::exclusive();
        // SAFETY: as `with_bytes`, and no other view of any buffer is out.
        Some(f(unsafe { core::slice::from_raw_parts_mut(p, n) }))
    }
}

thread_local! {
    /// The views of bytes lent out (`with_bytes`): how many, or -1 for one mutable view.
    static VIEWS: Cell<isize> = const { Cell::new(0) };
}

/// Whether bytes are lent out on this thread: JS must not run then.
pub(crate) fn viewing() -> bool {
    VIEWS.try_with(|v| v.get() != 0).unwrap_or(false)
}

/// A view of bytes being lent: all buffers count as one, since views of different buffers'
/// objects can share bytes.
struct View(isize);

impl View {
    fn shared() -> View {
        VIEWS.with(|v| {
            let n = v.get();
            assert!(n >= 0, "the bytes of a buffer are borrowed mutably (`with_bytes_mut`)");
            v.set(n + 1);
        });
        View(1)
    }

    fn exclusive() -> View {
        VIEWS.with(|v| {
            assert!(v.get() == 0, "the bytes of a buffer are borrowed already (`with_bytes`)");
            v.set(-1);
        });
        View(-1)
    }
}

impl Drop for View {
    fn drop(&mut self) {
        let _ = VIEWS.try_with(|v| v.set(if self.0 < 0 { 0 } else { v.get() - 1 }));
    }
}

/// An integer key that is an array index (below 2^32 - 1).
fn index(i: i64) -> Option<u64> {
    (0..u32::MAX as i64).contains(&i).then_some(i as u64)
}

/// Whether a key names an array's element or its `length` (what `delete` would make a hole of).
fn array_place(cx: &mut tsundere_core::native::Cx, key: &Handle) -> Result<bool, Throw> {
    if let Some(x) = key.as_f64() {
        return Ok(x >= 0.0 && x < u32::MAX as f64 && x.fract() == 0.0);
    }
    if !key.is_string() {
        return Ok(false);
    }
    let s = cx.to_rust_string(key)?;
    Ok(s == "length" || s.parse::<u32>().is_ok_and(|i| i != u32::MAX && i.to_string() == s))
}

mod sealed {
    use tsundere_core::native::Handle;

    /// The forms of a key.
    pub enum KeyRef<'a> {
        Name(&'a str),
        Int(i64),
        Value(&'a Handle),
    }

    pub trait Sealed {
        fn key(&self) -> KeyRef<'_>;
    }
}

use sealed::KeyRef;

/// A property key: a name (`&str`, `&String`), an integer (`i32`, `u32`, `usize`: an array's
/// index, or the property named by its digits), or a value (`&Value`: a string, a symbol, a
/// number), as `obj.name`, `obj[i]` and `obj[key]` are in JS.
pub trait Key: sealed::Sealed {}

impl sealed::Sealed for &str {
    fn key(&self) -> KeyRef<'_> {
        KeyRef::Name(self)
    }
}
impl Key for &str {}

impl sealed::Sealed for &String {
    fn key(&self) -> KeyRef<'_> {
        KeyRef::Name(self)
    }
}
impl Key for &String {}

impl sealed::Sealed for u32 {
    fn key(&self) -> KeyRef<'_> {
        KeyRef::Int(*self as i64)
    }
}
impl Key for u32 {}

impl sealed::Sealed for i32 {
    fn key(&self) -> KeyRef<'_> {
        KeyRef::Int(*self as i64)
    }
}
impl Key for i32 {}

impl sealed::Sealed for usize {
    fn key(&self) -> KeyRef<'_> {
        KeyRef::Int(i64::try_from(*self).unwrap_or(i64::MAX))
    }
}
impl Key for usize {}

impl sealed::Sealed for &Value<'_> {
    fn key(&self) -> KeyRef<'_> {
        KeyRef::Value(&self.h)
    }
}
impl Key for &Value<'_> {}

/// The element kind of a typed array.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum TypedArrayKind {
    /// `Int8Array`
    Int8,
    /// `Uint8Array`
    Uint8,
    /// `Uint8ClampedArray`
    Uint8Clamped,
    /// `Int16Array`
    Int16,
    /// `Uint16Array`
    Uint16,
    /// `Int32Array`
    Int32,
    /// `Uint32Array`
    Uint32,
    /// `Float32Array`
    Float32,
    /// `Float64Array`
    Float64,
}

impl TypedArrayKind {
    /// In the C API's order (`TSUN_I8` = 0, ...).
    pub(crate) const ALL: [TypedArrayKind; 9] = [
        TypedArrayKind::Int8,
        TypedArrayKind::Uint8,
        TypedArrayKind::Uint8Clamped,
        TypedArrayKind::Int16,
        TypedArrayKind::Uint16,
        TypedArrayKind::Int32,
        TypedArrayKind::Uint32,
        TypedArrayKind::Float32,
        TypedArrayKind::Float64,
    ];

    /// The bytes of one element.
    pub const fn size(self) -> usize {
        match self {
            TypedArrayKind::Int8 | TypedArrayKind::Uint8 | TypedArrayKind::Uint8Clamped => 1,
            TypedArrayKind::Int16 | TypedArrayKind::Uint16 => 2,
            TypedArrayKind::Int32 | TypedArrayKind::Uint32 | TypedArrayKind::Float32 => 4,
            TypedArrayKind::Float64 => 8,
        }
    }
}
