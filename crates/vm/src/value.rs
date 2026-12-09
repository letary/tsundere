//! A JS value as the host holds it: [`Value`].

use core::cell::{Cell, RefCell};
use core::marker::PhantomData;
use tsundere_core::host;
use tsundere_core::native::{Handle, Throw};

use crate::engine::Inner;
use crate::{Class, Context, ContextId, Exception};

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
    /// A BigInt (an integer of any size)
    BigInt,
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
        } else if h.is_bigint() {
            Type::BigInt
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

    /// Whether the value is a BigInt. The embedding API does no arithmetic on one: its text
    /// ([`to_string`](Value::to_string), [`Visit::BigInt`]) and its nearest number
    /// ([`as_bigint_f64`](Value::as_bigint_f64)) are what a host reads.
    pub fn is_bigint(&self) -> bool {
        self.h.is_bigint()
    }

    /// The number nearest to a BigInt's value (what `Number(x)` gives), when the value is one.
    pub fn as_bigint_f64(&self) -> Option<f64> {
        self.h.bigint_to_f64()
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
    /// its `toString`, which runs JS and may throw; a symbol throws a TypeError. A string is
    /// copied with no context entered; [`with_str`](Value::with_str) lends its text without
    /// the copy.
    pub fn to_string(&self, ctx: &Context<'e>) -> Result<String, Exception<'e>> {
        if let Some(s) = self.with_str(str::to_owned) {
            return Ok(s);
        }
        ctx.attempt(self.is_object(), |cx| cx.to_rust_string(&self.h))
    }

    /// `JSON.stringify(self)` as Rust text: `None` for a value JSON has no text for (undefined,
    /// a function, a symbol). The engine's own `JSON.stringify`, whatever a program did to the
    /// global `JSON`; an object's `toJSON` and getters run (JS), and a cycle throws a TypeError
    /// as in JS.
    ///
    /// ```
    /// # use tsundere_vm::Engine;
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let engine = Engine::new()?;
    /// let ctx = engine.context();
    /// let v = ctx.parse_json(r#"{"id": 7, "tags": ["a", "b"]}"#)?;
    /// assert_eq!(v.get(&ctx, "id")?.as_number(), Some(7.0));
    /// assert_eq!(v.to_json(&ctx)?.as_deref(), Some(r#"{"id":7,"tags":["a","b"]}"#));
    /// assert!(ctx.parse_json("{nope").is_err());
    /// # Ok(())
    /// # }
    /// ```
    pub fn to_json(&self, ctx: &Context<'e>) -> Result<Option<String>, Exception<'e>> {
        let text = ctx.attempt(true, |cx| crate::shared::json_stringify(cx, &self.h)).map(Value::new)?;
        Ok(text.with_str(str::to_owned))
    }

    /// Lends the text of a string to `f` (a lone surrogate as U+FFFD); `None` when the value is
    /// no string (no conversion: [`to_string`](Value::to_string) converts). No JS runs, and
    /// nothing is allocated: text that is ASCII (most text a program makes) is lent where the
    /// string keeps it, any other is converted into a buffer this thread keeps for the next call
    /// (a call inside `f` converts into one of its own).
    ///
    /// ```
    /// # use tsundere_vm::Engine;
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let engine = Engine::new()?;
    /// let ctx = engine.context();
    /// let s = ctx.string("node-12")?;
    /// assert_eq!(s.with_str(|t| t.starts_with("node-")), Some(true));
    /// let mut line = String::from("label: ");
    /// s.with_str(|t| line.push_str(t));
    /// assert_eq!((line.as_str(), s.string_len()), ("label: node-12", Some(7)));
    /// # Ok(())
    /// # }
    /// ```
    pub fn with_str<R>(&self, f: impl FnOnce(&str) -> R) -> Option<R> {
        let units = self.h.as_units()?;
        if let Some(ascii) = ascii(units) {
            return Some(f(ascii));
        }
        let mut f = Some(f);
        let lent = TEXT.try_with(|t| {
            let mut t = t.try_borrow_mut().ok()?;
            utf8_into(units, &mut t);
            f.take().map(|f| f(&t))
        });
        if let Ok(Some(r)) = lent {
            return Some(r);
        }
        // The buffer is lent already (a call inside `f`), or gone (the thread is ending).
        let mut own = String::new();
        utf8_into(units, &mut own);
        f.map(|f| f(&own))
    }

    /// Walks the whole value in one call into the engine, as a host reads a value into its own
    /// form (a tree of its data, JSON-like): `visit` gets each value it meets, in order. A value
    /// that is no container is one [`Visit`]; an array is [`Visit::Array`], its elements, then
    /// [`Visit::End`]; any other object (but a function, a typed array, an ArrayBuffer) is
    /// [`Visit::Object`], each own enumerable string-keyed member as a [`Visit::Key`] and its
    /// value, then `End`. Text and bytes are lent for the call of `visit`, which must not enter
    /// the engine (through a context it captured: that panics).
    ///
    /// The order is a guarantee: a member's [`Visit::Key`] comes before its value is read, so
    /// whatever reading the value does (a getter that runs, a getter that throws) happens after
    /// the visitor was told whose value it is, and the value's events follow the key.
    ///
    /// A getter (of a member, or a proxy's) runs JS, and what it throws ends the walk
    /// ([`WalkError::Thrown`], which names the member whose read threw), as does an `Err` of
    /// `visit` ([`WalkError::Stopped`]): the visitor decides what it refuses (a symbol, a
    /// function, a depth). A value that contains itself is walked until the native stack's
    /// budget throws a RangeError: a visitor that may meet one bounds the depth itself.
    ///
    /// ```
    /// # use tsundere_vm::{Engine, Visit};
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let engine = Engine::new()?;
    /// let ctx = engine.context();
    /// let v = ctx.parse_json(r#"{"id": 7, "tags": ["a", "b"]}"#)?;
    /// let mut seen = Vec::new();
    /// v.walk(&ctx, |visit| -> Result<(), ()> {
    ///     seen.push(match visit {
    ///         Visit::Object => "{".to_string(),
    ///         Visit::Array(n) => format!("[{n}"),
    ///         Visit::End => "}".to_string(),
    ///         Visit::Key(k) => format!("{k}:"),
    ///         Visit::Number(x) => x.to_string(),
    ///         Visit::String(s) => s.to_string(),
    ///         _ => "?".to_string(),
    ///     });
    ///     Ok(())
    /// })
    /// .map_err(|_| "walk")?;
    /// assert_eq!(seen.concat(), "{id:7tags:[2ab}}");
    /// # Ok(())
    /// # }
    /// ```
    pub fn walk<E>(&self, ctx: &Context<'e>, mut visit: impl FnMut(Visit<'_>) -> Result<(), E>) -> Result<(), WalkError<'e, E>> {
        let mut stopped = None;
        let mut key = None;
        let mut text = String::new();
        let r = ctx.attempt(true, |cx| match walk_in(cx, &self.h, &mut visit, &mut text) {
            Ok(()) => Ok(()),
            Err(Stop::Thrown(t)) => Err(t),
            // `walk_in` left the member's name in `text`.
            Err(Stop::Member(t)) => {
                key = Some(core::mem::take(&mut text));
                Err(t)
            }
            Err(Stop::Visitor(e)) => {
                stopped = Some(e);
                Ok(())
            }
        });
        match (r, stopped) {
            (Err(exception), _) => Err(WalkError::Thrown { exception, key }),
            (Ok(()), Some(e)) => Err(WalkError::Stopped(e)),
            (Ok(()), None) => Ok(()),
        }
    }

    /// The length of a string as JS counts it (`s.length`: UTF-16 code units), `None` for any
    /// other value. No JS runs.
    pub fn string_len(&self) -> Option<usize> {
        self.h.as_units().map(|u| u.len())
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
    /// and null have no properties (a TypeError, as in JS). An array's element that is there
    /// (below the length, no hole) is read with no context entered.
    #[inline]
    pub fn get(&self, ctx: &Context<'e>, key: impl Key) -> Result<Value<'e>, Exception<'e>> {
        let key = key.key();
        if let KeyRef::Int(i) = key
            && let Some(v) = u32::try_from(i).ok().and_then(|i| host::array_element(&self.h, i))
        {
            return Ok(Value::new(v));
        }
        self.get_entered(ctx, key)
    }

    /// `get` through an entry into the engine: one function for every kind of key, apart from
    /// the element read before it (which inlined `get` alone stays small).
    fn get_entered(&self, ctx: &Context<'e>, key: KeyRef<'_>) -> Result<Value<'e>, Exception<'e>> {
        ctx.attempt(true, |cx| match key {
            KeyRef::Name(n) => cx.get(&self.h, n),
            KeyRef::Atom(n) => cx.get(&self.h, n),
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
            KeyRef::Atom(n) => cx.set(&self.h, n, &v.h),
            KeyRef::Int(i) => match index(i) {
                Some(i) => cx.set_index(&self.h, i, &v.h),
                None => cx.set_key(&self.h, &Handle::integer(i), &v.h),
            },
            KeyRef::Value(k) => cx.set_key(&self.h, k, &v.h),
        })
    }

    /// Defines `self[key]` as an own data property holding `value`, writable, enumerable and
    /// configurable: JS's CreateDataPropertyOrThrow, what an object literal and `JSON.parse` do.
    /// Where [`set`](Value::set) assigns (a setter of the object or of its prototypes runs, a
    /// read-only property inherited refuses), `define` neither runs a setter nor consults the
    /// prototype: the property is the object's own after it, whatever was there or inherited. A
    /// TypeError when `self` is no object, or refuses it (frozen, not extensible, a property that
    /// is not configurable: an array's `length`). An array takes an index as its
    /// element (a dense array's converted to its kind, as an assignment does).
    ///
    /// It runs no JS for a plain object (but a typed field given an object, which converts it), a
    /// function, or an array (but a dense array given an object, which converts it too), with a
    /// key that is no object: such a definition is allowed
    /// while bytes are lent ([`with_bytes`](Value::with_bytes), a typed function's views), so a
    /// typed function that is lent a buffer can still build the object it returns. Anything else
    /// can run JS (a key that is an object converts through its `toString`; a proxy, whose trap
    /// JS has; a typed array, whose element converts the value into its bytes) and is refused
    /// then, as [`set`](Value::set) always is.
    ///
    /// ```
    /// # use tsundere_vm::{Engine, Value};
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let engine = Engine::new()?;
    /// let ctx = engine.context();
    /// ctx.eval("Object.defineProperty(Object.prototype, 'id', { set(v) { throw new Error('no') }, configurable: true });", "app.js")?;
    /// let o = ctx.object();
    /// assert!(o.set(&ctx, "id", 1).is_err()); // the inherited setter runs
    /// o.define(&ctx, "id", 1)?; // an own property, no setter run
    /// assert_eq!(o.get(&ctx, "id")?.as_number(), Some(1.0));
    /// // Allowed while bytes are lent: no JS can run.
    /// let pixels = ctx.typed_array(tsundere_vm::TypedArrayKind::Uint8, &[1, 2, 3])?;
    /// let stats = ctx.object();
    /// pixels.with_bytes(|px| stats.define(&ctx, "sum", px.iter().map(|&p| p as i32).sum::<i32>()))
    ///     .unwrap()?;
    /// assert_eq!(stats.get(&ctx, "sum")?.as_number(), Some(6.0));
    /// # Ok(())
    /// # }
    /// ```
    pub fn define(&self, ctx: &Context<'e>, key: impl Key, value: impl Into<Value<'e>>) -> Result<(), Exception<'e>> {
        let v = value.into();
        let key = key.key();
        // A plain object defines its own property (a typed field given an object converts it);
        // anything else goes the way of `Object.defineProperty` (a function's lazy `name`,
        // `length` and `prototype`, an array's elements and `length`).
        let plain = host::plain_define(&self.h, &v.h);
        let runs = !plain || matches!(key, KeyRef::Value(k) if k.is_object());
        ctx.attempt(runs, |cx| {
            if !self.h.is_object() {
                return Err(cx.type_error("Cannot define a property on a value that is no object"));
            }
            let key = key.handle(cx)?;
            if plain && !self.h.is_array() && !self.h.is_callable() {
                cx.create_data_property(&self.h, &key, &v.h)
            } else {
                crate::shared::define_value(cx, &self.h, &key, &v.h, true).map(drop)
            }
        })
    }

    /// `key in self`: an own property or one of the prototype chain. A TypeError when `self` is
    /// no object, as in JS.
    pub fn has(&self, ctx: &Context<'e>, key: impl Key) -> Result<bool, Exception<'e>> {
        ctx.attempt(true, |cx| match key.key() {
            KeyRef::Name(n) => crate::shared::has(cx, &self.h, n),
            k => {
                let key = k.handle(cx)?;
                cx.has_property(&self.h, &key)
            }
        })
    }

    /// `delete self[key]`, as `Reflect.deleteProperty`: false when the property is there and
    /// cannot be deleted, true once it is gone. An array's elements and `length` cannot be
    /// deleted here (a TypeError): the engine has no holes in its arrays.
    pub fn delete(&self, ctx: &Context<'e>, key: impl Key) -> Result<bool, Exception<'e>> {
        ctx.attempt(true, |cx| {
            let key = key.key().handle(cx)?;
            if self.h.is_array() && array_place(cx, &key)? {
                return Err(cx.type_error("Cannot delete an array's element or length: the engine's arrays have no holes"));
            }
            if !self.h.is_object() {
                return Err(cx.type_error("Cannot delete a property of a value that is no object"));
            }
            cx.delete_property(&self.h, &key)
        })
    }

    /// Defines `self[key]` as an accessor property with these functions (`None`: no getter, or
    /// no setter), enumerable and configurable: a property a native function computes on each
    /// read (`device.platform`). A TypeError when `self` is no object or refuses it (frozen).
    pub fn define_accessor(&self, ctx: &Context<'e>, key: impl Key, get: Option<&Value<'e>>, set: Option<&Value<'e>>) -> Result<(), Exception<'e>> {
        ctx.attempt(false, |cx| {
            if !self.h.is_object() {
                return Err(cx.type_error("Object.defineProperty called on non-object"));
            }
            let key = key.key().handle(cx)?;
            crate::shared::define_accessor(cx, &self.h, &key, get.map(|g| &g.h), set.map(|s| &s.h), true).map(drop)
        })
    }

    /// The object's own enumerable string keys, in JS's order (`Object.keys`); none for a
    /// primitive but a string (its indices). No JS runs.
    pub fn keys(&self, ctx: &Context<'e>) -> Vec<Value<'e>> {
        ctx.enter(false, |cx| cx.own_keys(&self.h)).into_iter().map(Value::new).collect()
    }

    // --- lists

    /// The length of an array (`a.length`, holes counted); `None` for any other value. No JS
    /// runs and no context is entered.
    pub fn array_len(&self) -> Option<u32> {
        host::array_length(&self.h)
    }

    /// The elements of an array, of a typed array (as numbers), or of any array-like (its
    /// `length`, then each index), in order: what `Array.from(self)` gives without an iterator.
    /// An array's elements that are there are read with no context entered; a hole, a getter of
    /// an array-like, its `length`'s conversion can run JS. A TypeError for undefined and null.
    pub fn elements(&self, ctx: &Context<'e>) -> Result<Vec<Value<'e>>, Exception<'e>> {
        if let Some(n) = self.array_len() {
            let mut out = Vec::with_capacity(n as usize);
            for i in 0..n {
                out.push(match host::array_element(&self.h, i) {
                    Some(v) => Value::new(v),
                    None => self.get(ctx, i)?,
                });
            }
            return Ok(out);
        }
        // A typed array of numbers at once; one of BigInts as an array-like (each element a BigInt).
        if let Some((kind, p, bytes)) = crate::shared::typed_array_data(&self.h).filter(|(k, _, _)| !k.is_bigint()) {
            let mut out = Vec::with_capacity(bytes / kind.size());
            // Read as a view is: not while the buffer is lent mutably (a typed function's
            // `&mut [T]`, `with_bytes_mut`), which panics.
            let _view = View::lend(&self.h, false);
            // SAFETY: the elements of a live typed array, read before anything can run JS, no
            // mutable view of them out.
            unsafe { typed_numbers(kind, p, bytes, |x| out.push(Value::from(x))) };
            return Ok(out);
        }
        let n = self.like_len(ctx)?;
        (0..n).map(|i| self.get(ctx, i)).collect()
    }

    /// The numbers of an array, a typed array or an array-like, each converted as ToNumber does,
    /// into `out` from its start: as many as fit, and the count the value has (so a caller sees
    /// a short or a long list). An array of numbers (an `f64[]` or any other) and a typed array
    /// are read with no context entered and no value made; an element that is no number
    /// converts (which can run JS: an object's `valueOf`). A typed array is read as a view of its
    /// buffer is ([`with_bytes`](Value::with_bytes)): not while the buffer is lent mutably (that
    /// panics).
    ///
    /// ```
    /// # use tsundere_vm::Engine;
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let engine = Engine::new()?;
    /// let ctx = engine.context();
    /// let m = ctx.array_of([1.0, 0.0, 0.0, 1.0]);
    /// let mut matrix = [0.0; 4];
    /// assert_eq!(m.read_numbers(&ctx, &mut matrix)?, 4);
    /// // Any length, into a vector of its own.
    /// let mut all = vec![0.0; m.array_len().unwrap_or(0) as usize];
    /// m.read_numbers(&ctx, &mut all)?;
    /// assert_eq!(all, matrix);
    /// # Ok(())
    /// # }
    /// ```
    pub fn read_numbers(&self, ctx: &Context<'e>, out: &mut [f64]) -> Result<usize, Exception<'e>> {
        if let Some(n) = self.array_len() {
            for (i, slot) in (0..n).zip(out.iter_mut()) {
                *slot = match host::array_element(&self.h, i).and_then(|v| v.as_f64()) {
                    Some(x) => x,
                    None => self.get(ctx, i)?.to_number(ctx)?,
                };
            }
            return Ok(n as usize);
        }
        // A typed array of BigInts as an array-like: ToNumber of a BigInt is the TypeError.
        if let Some((kind, p, bytes)) = crate::shared::typed_array_data(&self.h).filter(|(k, _, _)| !k.is_bigint()) {
            let mut slots = out.iter_mut();
            // As `elements`: not while the buffer is lent mutably.
            let _view = View::lend(&self.h, false);
            // SAFETY: the elements of a live typed array, read before anything can run JS, no
            // mutable view of them out.
            unsafe {
                typed_numbers(kind, p, bytes, |x| {
                    if let Some(slot) = slots.next() {
                        *slot = x;
                    }
                })
            };
            return Ok(bytes / kind.size());
        }
        let n = self.like_len(ctx)?;
        for (i, slot) in (0..n).zip(out.iter_mut()) {
            *slot = self.get(ctx, i)?.to_number(ctx)?;
        }
        Ok(n as usize)
    }

    /// LengthOfArrayLike, as far as an index here reaches.
    fn like_len(&self, ctx: &Context<'e>) -> Result<u32, Exception<'e>> {
        ctx.attempt(true, |cx| {
            if self.h.is_nullish() {
                return Err(cx.type_error("Cannot convert undefined or null to object"));
            }
            cx.length_of_array_like(&self.h)
        })
        .map(|n| n.min(u32::MAX as u64 - 1) as u32)
    }

    // --- functions

    /// `self.call(this, ...args)`: runs the function (JS or native) to its end. A TypeError when
    /// `self` is not a function.
    ///
    /// A JS function runs in the context it was made in ([`context_id`](Value::context_id)),
    /// whichever `ctx` the host calls it from: it reads that context's globals, and what it makes
    /// has that context's builtins. A native function runs as it is (one of the host's gets its
    /// own context, a builtin works in `ctx`). A JS function of a context the host has freed is
    /// not run: the call fails at once with an error whose
    /// [`context_freed`](Exception::context_freed) is true (a late callback to drop).
    pub fn call(&self, ctx: &Context<'e>, this: &Value<'e>, args: &[Value<'e>]) -> Result<Value<'e>, Exception<'e>> {
        // Measuring build (`profile`): the call's own time outside the VM's entry.
        #[cfg(feature = "profile")]
        let saved = tsundere_core::profile::set(tsundere_core::profile::T_CALL);
        let r = if ctx.is_late(&self.h) {
            ctx.late_call()
        } else {
            ctx.attempt(true, |cx| cx.call(&self.h, &this.h, Value::handles(args))).map(Value::new)
        };
        #[cfg(feature = "profile")]
        tsundere_core::profile::set(saved);
        r
    }

    /// `new self(...args)`. A TypeError when `self` is not a constructor. A class of a program
    /// runs in its own context, as [`call`](Value::call) has it, and is not run when the host has
    /// freed that context.
    pub fn construct(&self, ctx: &Context<'e>, args: &[Value<'e>]) -> Result<Value<'e>, Exception<'e>> {
        if ctx.is_late(&self.h) {
            return ctx.late_call();
        }
        ctx.attempt(true, |cx| cx.construct(&self.h, Value::handles(args), &self.h)).map(Value::new)
    }

    /// The context a JS function was made in: the one its program ran in, for a function, an
    /// arrow, a method or a class; its target's, for a bound function. `None` for a native
    /// function (the host's or a builtin) and for any other value. No JS runs.
    ///
    /// Such a function runs in that context when the host calls it ([`call`](Value::call)) and
    /// reads that context's globals whoever calls it; [`Context::is_live`] tells whether the host
    /// has freed it since (a late callback).
    pub fn context_id(&self) -> Option<ContextId> {
        host::function_context(&self.h).map(ContextId)
    }

    /// The signature of a typed function ([`Context::function`], a [`Class`]'s typed method):
    /// its parameters' types and its result's, as the function carries them; `None` for any
    /// other value. No JS runs.
    ///
    /// ```
    /// # use tsundere_vm::{Engine, TypeKind};
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let engine = Engine::new()?;
    /// let ctx = engine.context();
    /// let f = ctx.function("move", |id: u32, x: f32, label: Option<&str>| id as f32 + x + label.map_or(0.0, |l| l.len() as f32));
    /// let sig = f.signature().unwrap();
    /// let kinds: Vec<TypeKind> = sig.params.iter().map(|p| p.kind).collect();
    /// assert_eq!(kinds, [TypeKind::U32, TypeKind::F32, TypeKind::Str]);
    /// assert_eq!((sig.result.kind, sig.required), (TypeKind::F32, 2));
    /// assert!(ctx.function_untyped("any", 0, |_, _, _| Ok(tsundere_vm::Value::undefined())).signature().is_none());
    /// # Ok(())
    /// # }
    /// ```
    pub fn signature(&self) -> Option<&crate::Signature> {
        // SAFETY: the signature lives as long as the function object, which `self` holds.
        host::signature(&self.h).map(|s| unsafe { &*s })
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

    /// Where the bytes of an ArrayBuffer, or of a typed array (its elements'), are and how many;
    /// `None` for any other value. No JS runs. The pointer is never null (dangling when there
    /// are none). For a host that hands the bytes to code that takes a pointer (a native
    /// engine), or holds views of several buffers in ways the closures of
    /// [`with_bytes`](Value::with_bytes) cannot say.
    ///
    /// The pointer is valid for reads and writes of that many bytes for as long as the buffer
    /// lives, which is while this value or anything else holds it (a typed array over it, a
    /// [`Persistent`](crate::Persistent), JS): the engine never moves, resizes or detaches a
    /// buffer (it has no `transfer`, no resizable buffers), and frees one only when its last
    /// owner is gone. A host that keeps the pointer past this value (across a frame) keeps the
    /// value too.
    ///
    /// What else reads and writes the bytes is JS, while it runs, and the views this API lends.
    /// So a reference made from the pointer (`slice::from_raw_parts_mut`) must not be alive
    /// across anything that can run JS (a call, a getter, a conversion of an object, a job), nor
    /// while a view of the same buffer is lent ([`with_bytes_mut`](Value::with_bytes_mut), or
    /// [`with_bytes`](Value::with_bytes) for a mutable reference); two references made from it
    /// follow Rust's rules between themselves (a typed array and its buffer share their bytes).
    pub fn raw_bytes(&self) -> Option<(*mut u8, usize)> {
        if let Some((_, p, n)) = crate::shared::typed_array_data(&self.h) {
            return Some((p, n));
        }
        crate::shared::array_buffer_data(&self.h).map(|(p, n)| (if n == 0 { core::ptr::NonNull::<u8>::dangling().as_ptr() } else { p }, n))
    }

    /// Lends the bytes of an ArrayBuffer, or of a typed array (its elements' bytes, in the
    /// machine's byte order), to `f`; `None` for any other value.
    ///
    /// No JS may run while they are lent, since JS could write them: an operation of the engine
    /// that can run JS panics when `f` asks for one (making values does not, nor reading what a
    /// value is, nor defining a property of a plain object or an array with
    /// [`define`](Value::define)). Views are borrowed by buffer, as a `RefCell` is: shared views of
    /// one buffer nest, a mutable one ([`with_bytes_mut`](Value::with_bytes_mut)) of the same
    /// buffer cannot be taken inside (that panics), and views of other buffers are independent. A
    /// typed array's view borrows its whole buffer: two typed arrays over one ArrayBuffer are one
    /// buffer.
    ///
    /// ```
    /// # use tsundere_vm::{Engine, TypedArrayKind};
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let engine = Engine::new()?;
    /// let ctx = engine.context();
    /// let input = ctx.typed_array(TypedArrayKind::Uint8, &[1, 2, 3])?;
    /// let output = ctx.typed_array(TypedArrayKind::Uint8, &[0; 3])?;
    /// // One buffer read while another is written.
    /// input.with_bytes(|src| output.with_bytes_mut(|dst| dst.copy_from_slice(src)));
    /// assert_eq!(output.get(&ctx, 2)?.as_number(), Some(3.0));
    /// # Ok(())
    /// # }
    /// ```
    pub fn with_bytes<R>(&self, f: impl FnOnce(&[u8]) -> R) -> Option<R> {
        let (p, n) = self.raw_bytes()?;
        let _view = View::lend(&self.h, false);
        // SAFETY: the buffer lives while `self` holds it and never moves or shrinks; while the
        // view is out no JS runs (`View`) and no mutable view of the buffer exists.
        Some(f(unsafe { core::slice::from_raw_parts(p, n) }))
    }

    /// [`with_bytes`](Value::with_bytes), mutably. No other view of the same buffer may be out
    /// (that panics), and none can be taken inside `f`.
    pub fn with_bytes_mut<R>(&self, f: impl FnOnce(&mut [u8]) -> R) -> Option<R> {
        let (p, n) = self.raw_bytes()?;
        let _view = View::lend(&self.h, true);
        // SAFETY: as `with_bytes`, and no other view of the buffer is out.
        Some(f(unsafe { core::slice::from_raw_parts_mut(p, n) }))
    }
}

/// What [`Value::walk`] meets, in order.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Visit<'a> {
    /// `undefined`
    Undefined,
    /// `null`
    Null,
    /// A boolean.
    Bool(bool),
    /// A number.
    Number(f64),
    /// A string's text (a lone surrogate as U+FFFD), lent for the call.
    String(&'a str),
    /// A symbol.
    Symbol,
    /// A BigInt: its decimal text (`-` first for a negative one, no `n`), lent for the call.
    BigInt(&'a str),
    /// A function (of any kind); not walked into.
    Function,
    /// A typed array's elements, with its kind, or an ArrayBuffer's bytes (`None`), lent for the
    /// call.
    Bytes(Option<TypedArrayKind>, &'a [u8]),
    /// An array of this many elements: each follows, then [`Visit::End`].
    Array(u32),
    /// Any other object: each own enumerable string-keyed member follows, as a [`Visit::Key`]
    /// and its value, then [`Visit::End`].
    Object,
    /// The name of the member whose value comes next.
    Key(&'a str),
    /// The end of the array or the object last begun.
    End,
}

/// Why [`Value::walk`] stopped.
#[derive(Debug)]
pub enum WalkError<'e, E> {
    /// What JS threw: a getter, a proxy's trap, the native stack's budget (a value too deep or
    /// that contains itself).
    Thrown {
        /// The exception.
        exception: Exception<'e>,
        /// The name of the object's member whose read threw (its getter, a proxy's `get`), which
        /// is the last [`Visit::Key`] the visitor saw; `None` when the throw came from anything
        /// else (an array's element, the stack's budget, a proxy's `ownKeys`).
        key: Option<String>,
    },
    /// What the visitor returned.
    Stopped(E),
}

/// Why `walk_in` stopped: what JS threw; what JS threw while a member was read, whose name is
/// then in the text buffer (no larger result for every return of the walk to carry); what the
/// visitor returned.
enum Stop<E> {
    Thrown(Throw),
    Member(Throw),
    Visitor(E),
}

/// Calls the visitor with `x`, the engine barred meanwhile (`engine::WALK`).
fn call_visitor<E>(visit: &mut dyn FnMut(Visit<'_>) -> Result<(), E>, x: Visit<'_>) -> Result<(), Stop<E>> {
    struct Bar;
    impl Drop for Bar {
        fn drop(&mut self) {
            crate::engine::unbar(crate::engine::WALK);
        }
    }
    crate::engine::bar(crate::engine::WALK);
    let _bar = Bar;
    visit(x).map_err(Stop::Visitor)
}

/// The walk of `v` (`Value::walk`), in the `Cx` of one entry. `text` is the buffer text that is
/// not ASCII is converted into.
fn walk_in<E>(cx: &mut tsundere_core::native::Cx, v: &Handle, visit: &mut dyn FnMut(Visit<'_>) -> Result<(), E>, text: &mut String) -> Result<(), Stop<E>> {
    let leaf = call_visitor::<E>;
    if let Some(x) = v.as_f64() {
        return leaf(visit, Visit::Number(x));
    }
    if let Some(units) = v.as_units() {
        let s = match ascii(units) {
            Some(s) => s,
            None => {
                utf8_into(units, text);
                text.as_str()
            }
        };
        return leaf(visit, Visit::String(s));
    }
    if v.is_bigint() {
        let t = v.bigint_decimal().unwrap_or_default();
        return leaf(visit, Visit::BigInt(&t));
    }
    if !v.is_object() {
        let x = if v.is_undefined() {
            Visit::Undefined
        } else if v.is_null() {
            Visit::Null
        } else if let Some(b) = v.as_bool() {
            Visit::Bool(b)
        } else {
            Visit::Symbol
        };
        return leaf(visit, x);
    }
    if v.is_callable() {
        return leaf(visit, Visit::Function);
    }
    let bytes = crate::shared::typed_array_data(v).map(|(k, p, n)| (Some(k), p, n)).or_else(|| crate::shared::array_buffer_data(v).map(|(p, n)| (None, p, n)));
    if let Some((kind, p, n)) = bytes {
        let _view = View::lend(v, false);
        let p = if n == 0 { core::ptr::NonNull::<u8>::dangling().as_ptr() } else { p };
        // SAFETY: the buffer lives while `v` holds it; while the view is out no JS runs.
        return leaf(visit, Visit::Bytes(kind, unsafe { core::slice::from_raw_parts(p, n) }));
    }
    cx.check_stack().map_err(Stop::Thrown)?;
    if let Some(n) = host::array_length(v) {
        leaf(visit, Visit::Array(n))?;
        for i in 0..n {
            let e = match host::array_element(v, i) {
                Some(e) => e,
                None => cx.get_index(v, i as u64).map_err(Stop::Thrown)?,
            };
            walk_in(cx, &e, visit, text)?;
        }
        return leaf(visit, Visit::End);
    }
    leaf(visit, Visit::Object)?;
    for key in cx.own_keys(v) {
        // The key before the value is read: what a getter throws comes after the visitor saw
        // whose value it was.
        let units = key.as_units().expect("an own string key");
        match ascii(units) {
            Some(k) => leaf(visit, Visit::Key(k))?,
            None => {
                utf8_into(units, text);
                leaf(visit, Visit::Key(text))?;
            }
        }
        let member = match cx.get_key(v, &key) {
            Ok(m) => m,
            Err(t) => return Err(member_threw(t, &key, text)),
        };
        walk_in(cx, &member, visit, text)?;
    }
    leaf(visit, Visit::End)
}

/// The read of the member `key` threw: its name into `text`, for `walk` to give the error.
#[cold]
#[inline(never)]
fn member_threw<E>(t: Throw, key: &Handle, text: &mut String) -> Stop<E> {
    utf8_into(key.as_units().expect("an own string key"), text);
    Stop::Member(t)
}

/// The units of a string as text when they are ASCII (as they are, no copy).
pub(crate) fn ascii(units: tsundere_core::native::Units<'_>) -> Option<&str> {
    match units {
        // SAFETY: ASCII is UTF-8.
        tsundere_core::native::Units::Narrow(b) if b.is_ascii() => Some(unsafe { core::str::from_utf8_unchecked(b) }),
        _ => None,
    }
}

/// The units of a string as UTF-8 into `out` (emptied first; a lone surrogate as U+FFFD).
pub(crate) fn utf8_into(units: tsundere_core::native::Units<'_>, out: &mut String) {
    use tsundere_core::native::Units;
    out.clear();
    match units {
        Units::Narrow(b) => out.extend(b.iter().map(|&c| c as char)),
        Units::Wide(w) => out.extend(char::decode_utf16(w.iter().copied()).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))),
    }
}

/// Calls `f` with each element of a typed array of numbers, as a number.
///
/// # Safety
///
/// `p` and `bytes` are a live typed array's elements of `kind` (`shared::typed_array_data`), not
/// a kind of BigInts.
unsafe fn typed_numbers(kind: TypedArrayKind, p: *mut u8, bytes: usize, mut f: impl FnMut(f64)) {
    let n = bytes / kind.size();
    macro_rules! each {
        ($t:ty) => {
            for i in 0..n {
                // SAFETY: the caller's promise; elements are in the machine's byte order, maybe
                // unaligned for the host's type.
                f(unsafe { (p as *const $t).add(i).read_unaligned() } as f64)
            }
        };
    }
    match kind {
        TypedArrayKind::Int8 => each!(i8),
        TypedArrayKind::Uint8 | TypedArrayKind::Uint8Clamped => each!(u8),
        TypedArrayKind::Int16 => each!(i16),
        TypedArrayKind::Uint16 => each!(u16),
        TypedArrayKind::Int32 => each!(i32),
        TypedArrayKind::Uint32 => each!(u32),
        TypedArrayKind::Float32 => each!(f32),
        TypedArrayKind::Float64 => each!(f64),
        TypedArrayKind::BigInt64 | TypedArrayKind::BigUint64 => unreachable!("typed_numbers of BigInts"),
    }
}

thread_local! {
    /// The buffer `with_str` converts text that is not ASCII into, kept for the next call.
    static TEXT: RefCell<String> = const { RefCell::new(String::new()) };
}

thread_local! {
    /// The views of bytes lent out (`with_bytes`, `with_bytes_mut`): each its buffer's bytes (all
    /// of them, whichever part was asked for) and whether it is mutable. Views of buffers whose
    /// bytes overlap (one buffer seen through several typed arrays, external buffers over the same
    /// memory) are told apart by the bytes, not by the objects.
    /// (How many: `engine::LENT`, which every entry reads with no borrow.)
    static VIEWS: RefCell<Vec<(usize, usize, bool)>> = const { RefCell::new(Vec::new()) };
}

/// A view of a buffer's bytes being lent (`VIEWS`), given back when dropped.
pub(crate) struct View((usize, usize, bool));

impl View {
    /// Lends the bytes of the buffer `v` is or views: panics when a view of them is out that
    /// this one would alias (any for a mutable one, a mutable one for a shared one).
    fn lend(v: &Handle, mutable: bool) -> View {
        let (p, n) = tsundere_core::host::buffer_extent(v).unwrap_or((core::ptr::null_mut(), 0));
        match View::try_lend(p as usize, p as usize + n, mutable) {
            Ok(view) => view,
            Err(true) => panic!("the bytes of this buffer are borrowed mutably (`with_bytes_mut`)"),
            Err(false) => panic!("the bytes of this buffer are borrowed already (`with_bytes`)"),
        }
    }

    /// Lends the bytes `start..end`, or says why not: a view is out that this one would alias,
    /// mutable (`Err(true)`) or shared while this one is mutable (`Err(false)`).
    pub(crate) fn try_lend(start: usize, end: usize, mutable: bool) -> Result<View, bool> {
        View::push(start, end, mutable).map(|()| View((start, end, mutable)))
    }

    /// `try_lend` with no guard: the view is given back by the `Lending` it was lent under.
    pub(crate) fn push(start: usize, end: usize, mutable: bool) -> Result<(), bool> {
        let this = (start, end, mutable);
        // The views of a fast entry's call first: they were lent before any of `VIEWS` (none was
        // out then, `Quick`).
        if let Some(other) = Quick::refuses(this) {
            return Err(other);
        }
        VIEWS.with(|views| {
            let mut views = views.borrow_mut();
            if let Some(&(_, _, other)) = views.iter().find(|w| refuses(&this, w)) {
                return Err(other);
            }
            views.push(this);
            crate::engine::bar(crate::engine::LENT);
            Ok(())
        })
    }
}

/// Whether the view `this` may not be lent while `other` is: they share a byte (an empty buffer
/// shares none with any) and one of the two is mutable.
#[inline(always)]
pub(crate) fn refuses(this: &(usize, usize, bool), other: &(usize, usize, bool)) -> bool {
    let overlaps = this.0 < this.1 && other.0 < other.1 && other.0 < this.1 && this.0 < other.1;
    overlaps && (this.2 || other.2)
}

thread_local! {
    /// The views a fast entry's call lends while its closure runs (`typed::QuickLent`): its
    /// arguments (null when no call lends any), how many, and its function's signature, which says
    /// which of them are lent and how (a parameter of kind `View`, `MUTABLE` or not; an optional
    /// one given null or undefined, or no argument, lends nothing). Their bytes are found only when
    /// a lending inside the call asks (`View::push`). A call's views are set only when nothing is
    /// lent already (`engine::barred` is 0: every view of `VIEWS` bars `LENT`), and while they are
    /// out JS cannot run, so no other fast entry's call can begin: one call's at a time.
    static QUICK: Quick = const { Quick { args: Cell::new(core::ptr::null()), argc: Cell::new(0), signature: Cell::new(core::ptr::null()) } };
}

/// What `QUICK` holds.
pub(crate) struct Quick {
    args: Cell<*const Handle>,
    argc: Cell<usize>,
    signature: Cell<*const tsundere_core::host::Signature>,
}

impl Quick {
    /// The views of a call of `args` to a function of `signature` are the ones a lending inside
    /// the call sees, until `clear`. The arguments stay where they are meanwhile.
    #[inline(always)]
    pub(crate) fn lent(args: &[Value<'_>], signature: &'static tsundere_core::host::Signature) {
        let _ = QUICK.try_with(|q| {
            q.args.set(args.as_ptr() as *const Handle);
            q.argc.set(args.len());
            q.signature.set(signature);
        });
    }

    /// The call's views are given back.
    #[inline(always)]
    pub(crate) fn clear() {
        let _ = QUICK.try_with(|q| q.args.set(core::ptr::null()));
    }

    /// Whether the view `this` may not be lent while a fast entry's call lends its views: the
    /// first of them it aliases, mutable or not (`View::push`'s answer).
    fn refuses(this: (usize, usize, bool)) -> Option<bool> {
        use tsundere_core::host::{TypeDesc, TypeKind};
        let (args, argc, signature) = QUICK.try_with(|q| (q.args.get(), q.argc.get(), q.signature.get())).ok()?;
        if args.is_null() {
            return None;
        }
        // SAFETY: a call's arguments and its function's signature, alive while `args` is set
        // (`lent`, `clear`).
        let (args, params) = unsafe { (core::slice::from_raw_parts(args, argc), (*signature).params) };
        let mut at = 0;
        for t in params {
            if !crate::typed::is_arg(*t) {
                continue;
            }
            at += 1;
            if t.kind != TypeKind::View {
                continue;
            }
            // A typed array or an ArrayBuffer (what `quick` took); null, undefined or no
            // argument lends nothing.
            let Some((p, n)) = args.get(at - 1).and_then(tsundere_core::host::buffer_extent) else { continue };
            let w = (p as usize, p as usize + n, t.flags & TypeDesc::MUTABLE != 0);
            if refuses(&this, &w) {
                return Some(w.2);
            }
        }
        None
    }
}

/// The views a typed call lends (`View::push`), given back together: when the call says so
/// (`give_back`), which is before its result is made unless the result may borrow them, or when
/// it is dropped (a refused argument, a panic). They are the views lent after it was made, the
/// last ones of `VIEWS`: what a call's closure lends of its own it gives back before it returns.
pub(crate) struct Lending(usize);

impl Lending {
    /// Starts a call's lending; `views` false (a call of no view parameter) reads nothing.
    #[inline(always)]
    pub(crate) fn new(views: bool) -> Lending {
        Lending(if views { VIEWS.with(|v| v.borrow().len()) } else { usize::MAX })
    }

    /// Gives back the views lent since `new`, once.
    #[inline(always)]
    pub(crate) fn give_back(&mut self) {
        if self.0 != usize::MAX {
            let from = core::mem::replace(&mut self.0, usize::MAX);
            let _ = VIEWS.try_with(|views| {
                let mut views = views.borrow_mut();
                let lent = views.len().saturating_sub(from);
                views.truncate(from);
                crate::engine::unbar(crate::engine::LENT * lent as u64);
            });
        }
    }
}

impl Drop for Lending {
    #[inline(always)]
    fn drop(&mut self) {
        self.give_back();
    }
}

impl Drop for View {
    fn drop(&mut self) {
        let _ = VIEWS.try_with(|views| {
            let mut views = views.borrow_mut();
            // Views are given back in the order they were lent, most of the time: the last one.
            if views.last() == Some(&self.0) {
                views.pop();
                crate::engine::unbar(crate::engine::LENT);
            } else if let Some(at) = views.iter().rposition(|w| *w == self.0) {
                views.remove(at);
                crate::engine::unbar(crate::engine::LENT);
            }
        });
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
    use tsundere_core::native::{Cx, Handle, Name, Throw};

    /// The forms of a key.
    pub enum KeyRef<'a> {
        Name(&'a str),
        Atom(Name),
        Int(i64),
        Value(&'a Handle),
    }

    impl KeyRef<'_> {
        /// The key as a property key value (a string, a number, a symbol).
        pub fn handle(&self, cx: &mut Cx) -> Result<Handle, Throw> {
            match *self {
                KeyRef::Name(n) => cx.string(n),
                KeyRef::Atom(n) => Ok(cx.name_key(n)),
                KeyRef::Int(i) => Ok(Handle::integer(i)),
                KeyRef::Value(k) => Ok(k.clone()),
            }
        }
    }

    pub trait Sealed {
        fn key(&self) -> KeyRef<'_>;
    }
}

pub(crate) use sealed::KeyRef;

/// A property key: a name (`&str`, `&String`, or a [`Name`] interned once), an integer (`i32`,
/// `u32`, `usize`: an array's index, or the property named by its digits), or a value (`&Value`:
/// a string, a symbol, a number), as `obj.name`, `obj[i]` and `obj[key]` are in JS.
pub trait Key: sealed::Sealed {}

/// A property name interned once ([`Context::name`]): as a [`Key`], an access by it finds the
/// property with no text looked up, which a name given as `&str` is each time. `Copy` and
/// `'static`: names are the process's and never freed, so a host makes its names once (at
/// start, in a native function's setup) and keeps them for good, for any context and any later
/// engine.
///
/// ```
/// # use tsundere_vm::Engine;
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// let engine = Engine::new()?;
/// let ctx = engine.context();
/// let x = ctx.name("x");
/// let point = ctx.object();
/// point.set(&ctx, x, 3)?;
/// assert_eq!(point.get(&ctx, x)?.as_number(), Some(3.0));
/// assert!(point.has(&ctx, x)? && point.get(&ctx, "x")?.as_number() == Some(3.0));
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(transparent)]
pub struct Name(pub(crate) tsundere_core::native::Name);

impl sealed::Sealed for Name {
    fn key(&self) -> KeyRef<'_> {
        KeyRef::Atom(self.0)
    }
}
impl Key for Name {}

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
    /// `BigInt64Array`: elements that are BigInts, each an `i64`
    BigInt64,
    /// `BigUint64Array`: elements that are BigInts, each a `u64`
    BigUint64,
}

impl TypedArrayKind {
    /// In the C API's order (`TSUN_I8` = 0, ...).
    pub(crate) const ALL: [TypedArrayKind; 11] = [
        TypedArrayKind::Int8,
        TypedArrayKind::Uint8,
        TypedArrayKind::Uint8Clamped,
        TypedArrayKind::Int16,
        TypedArrayKind::Uint16,
        TypedArrayKind::Int32,
        TypedArrayKind::Uint32,
        TypedArrayKind::Float32,
        TypedArrayKind::Float64,
        TypedArrayKind::BigInt64,
        TypedArrayKind::BigUint64,
    ];

    /// The bytes of one element.
    pub const fn size(self) -> usize {
        match self {
            TypedArrayKind::Int8 | TypedArrayKind::Uint8 | TypedArrayKind::Uint8Clamped => 1,
            TypedArrayKind::Int16 | TypedArrayKind::Uint16 => 2,
            TypedArrayKind::Int32 | TypedArrayKind::Uint32 | TypedArrayKind::Float32 => 4,
            TypedArrayKind::Float64 | TypedArrayKind::BigInt64 | TypedArrayKind::BigUint64 => 8,
        }
    }

    /// Whether the elements are BigInts.
    pub(crate) const fn is_bigint(self) -> bool {
        matches!(self, TypedArrayKind::BigInt64 | TypedArrayKind::BigUint64)
    }
}
