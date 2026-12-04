//! Host classes: JS objects that own a Rust value, [`Class`].

use core::marker::PhantomData;
use core::sync::atomic::{AtomicU32, Ordering};
use tsundere_core::native::{Handle, Trace};

use crate::engine::{Inner, finalize};
use crate::{Context, ErrorKind, Key, Value};

/// The classes' numbers: one sequence for the process, so that no two classes of any engine
/// share one.
static NEXT: AtomicU32 = AtomicU32::new(1);

/// A class of host objects: JS objects that own a Rust value of type `T` (an "owned handle" of a
/// native resource), made with [`Context::class`].
///
/// - [`wrap`](Class::wrap) makes an instance: a JS object that owns its `T`, which is dropped
///   when the object is freed (its last owner gone, or a collection that finds it in a cycle
///   nothing else holds, or the engine dropped), exactly once.
/// - [`Value::downcast`] gives the `T` of an instance back, shared (`&T`).
/// - [`method`](Class::method), [`getter`](Class::getter) and [`setter`](Class::setter) put
///   typed functions on the class's prototype, which every instance inherits from, each given
///   the `&T` of the instance it was called on (a TypeError for any other `this`), and its
///   arguments converted ([`Context::function`]'s rules); `method_untyped` and the others take
///   the arguments as they are.
///
/// A `Class` is a number (`Copy`, `'static`): a native function can keep one to make instances
/// or to downcast its arguments. Its prototype is the engine's, made in the context that made
/// the class; using a class with another engine panics.
///
/// `T` gives no reference to JS values to the collector (a `Value` cannot be kept in it, being
/// tied to its engine): what an instance refers to on the JS side goes in the object's own
/// properties. Its `Drop` runs while the engine frees the object, so it must not enter the
/// engine (that aborts the process) and must not panic (that aborts too).
///
/// ```
/// # use std::cell::Cell;
/// # use tsundere_vm::{Engine, Value};
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// struct Counter {
///     n: Cell<i32>,
/// }
///
/// let engine = Engine::new()?;
/// let ctx = engine.context();
/// let counter = ctx.class::<Counter>("Counter");
/// counter.method(&ctx, "add", |c: &Counter, by: Option<i32>| c.n.set(c.n.get() + by.unwrap_or(1)));
/// counter.getter(&ctx, "n", |c: &Counter| c.n.get());
/// ctx.global().set(&ctx, "c", counter.wrap(&ctx, Counter { n: Cell::new(0) }))?;
/// ctx.eval("c.add(); c.add(4); globalThis.n = c.n;", "app.js")?;
/// assert_eq!(ctx.global().get(&ctx, "n")?.as_number(), Some(5.0));
/// let c = ctx.global().get(&ctx, "c")?;
/// assert_eq!(c.downcast(counter).map(|c| c.n.get()), Some(5));
/// # Ok(())
/// # }
/// ```
pub struct Class<T: 'static> {
    id: u32,
    engine: u64,
    _t: PhantomData<fn(T) -> T>,
}

impl<T: 'static> Clone for Class<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: 'static> Copy for Class<T> {}

impl<T: 'static> From<&Class<T>> for Class<T> {
    /// The class (`value.downcast(&class)` as well as `value.downcast(class)`).
    fn from(class: &Class<T>) -> Class<T> {
        *class
    }
}

impl<T: 'static> core::fmt::Debug for Class<T> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Class").field("id", &self.id).field("type", &core::any::type_name::<T>()).finish()
    }
}

/// What an instance carries: its class and its Rust value, in a box of its own (so that the
/// engine's references to this record never cover the value the host borrows).
pub(crate) struct Host<T: 'static> {
    pub(crate) class: u32,
    pub(crate) value: *mut T,
}

impl<T: 'static> Trace for Host<T> {}

impl<T: 'static> Drop for Host<T> {
    fn drop(&mut self) {
        let value = self.value;
        // SAFETY: the box `wrap` made, dropped once, with the object.
        finalize(|| drop(unsafe { Box::from_raw(value) }));
    }
}

impl<T: 'static> Class<T> {
    pub(crate) fn make(ctx: &Context<'_>, name: &str) -> Class<T> {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let prototype = ctx.enter(false, |cx| {
            let p = cx.object();
            // `[object Name]` for `Object.prototype.toString`, and a name for a debugger.
            if let Ok(name) = cx.string(name) {
                let tag = Handle::well_known(tsundere_core::native::WellKnown::ToStringTag);
                let d = tsundere_core::native::Descriptor { value: Some(name), writable: Some(false), enumerable: Some(false), configurable: Some(true), ..Default::default() };
                let _ = cx.define_property(&p, &tag, &d, false);
            }
            p
        });
        ctx.inner.classes.borrow_mut().push((id, prototype));
        Class { id, engine: ctx.inner.serial, _t: PhantomData }
    }

    pub(crate) fn id(self) -> u32 {
        self.id
    }

    /// The prototype, from the engine of `inner` (whose class this must be).
    fn prototype_of(self, inner: &Inner) -> Handle {
        assert!(self.engine == inner.serial, "a class used with another engine than the one that made it");
        let classes = inner.classes.borrow();
        classes.iter().find(|(id, _)| *id == self.id).map(|(_, p)| p.clone()).expect("a class of this engine")
    }

    /// A new instance: a JS object that inherits from the class's prototype and owns `value`.
    pub fn wrap<'e>(&self, ctx: &Context<'e>, value: T) -> Value<'e> {
        let prototype = self.prototype_of(ctx.inner);
        let host = Host { class: self.id, value: Box::into_raw(Box::new(value)) };
        Value::new(ctx.enter(false, |cx| cx.new_object_with_prototype(&prototype, host)))
    }

    /// The prototype every instance inherits from: a plain object, to put properties on.
    pub fn prototype<'e>(&self, ctx: &Context<'e>) -> Value<'e> {
        Value::new(self.prototype_of(ctx.inner))
    }

    /// A typed method on the prototype: `name(...args)` called on an instance runs `f` with that
    /// instance's `&T` and the arguments converted as a typed function's are
    /// ([`Context::function`]); called on anything else it throws a TypeError. Not enumerable,
    /// as a class's methods in JS. The name is any key (text, a [`Name`](crate::Name), a
    /// symbol); the function's own `name` is its text (`[description]` for a symbol).
    ///
    /// ```
    /// # use std::cell::Cell;
    /// # use tsundere_vm::Engine;
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// struct Counter {
    ///     n: Cell<i32>,
    /// }
    /// let engine = Engine::new()?;
    /// let ctx = engine.context();
    /// let counter = ctx.class::<Counter>("Counter");
    /// counter.method(&ctx, "add", |c: &Counter, by: Option<i32>| c.n.set(c.n.get() + by.unwrap_or(1)));
    /// counter.getter(&ctx, "n", |c: &Counter| c.n.get());
    /// counter.setter(&ctx, "n", |c: &Counter, n: i32| c.n.set(n));
    /// ctx.global().set(&ctx, "c", counter.wrap(&ctx, Counter { n: Cell::new(0) }))?;
    /// ctx.eval("c.add(); c.add(4); c.n *= 10; globalThis.n = c.n;", "app.js")?;
    /// assert_eq!(ctx.global().get(&ctx, "n")?.as_number(), Some(50.0));
    /// # Ok(())
    /// # }
    /// ```
    pub fn method<M, F: crate::TypedMethod<T, M>>(&self, ctx: &Context<'_>, name: impl Key, f: F) {
        let Some((key, name)) = key_and_text(ctx, name) else { return };
        let what = format!("{name} called on an object that is not an instance of its class");
        let m = self.typed(ctx, &name, what, f);
        self.define(ctx, &key, &m);
    }

    /// A typed getter on the prototype: reading `name` of an instance runs `f` with its `&T`.
    /// Configurable, not enumerable; with no setter, a write to it is a TypeError in strict
    /// code ([`setter`](Class::setter) adds one). The name is any key, as a method's.
    pub fn getter<M, F: crate::TypedMethod<T, M>>(&self, ctx: &Context<'_>, name: impl Key, f: F) {
        let Some((key, name)) = key_and_text(ctx, name) else { return };
        let what = format!("the getter of {name} called on an object that is not an instance of its class");
        let g = self.typed(ctx, &name, what, f);
        self.accessor(ctx, &key, Some(&g), None);
    }

    /// A typed setter on the prototype: writing `name` of an instance runs `f` with its `&T` and
    /// the value written, converted by its parameter's type. Kept beside a getter of the same
    /// name.
    pub fn setter<M, F: crate::TypedMethod<T, M>>(&self, ctx: &Context<'_>, name: impl Key, f: F) {
        let Some((key, name)) = key_and_text(ctx, name) else { return };
        let what = format!("the setter of {name} called on an object that is not an instance of its class");
        let s = self.typed(ctx, &name, what, f);
        self.accessor(ctx, &key, None, Some(&s));
    }

    /// The function of a typed method.
    fn typed<'e, M, F: crate::TypedMethod<T, M>>(&self, ctx: &Context<'e>, name: &str, what: String, f: F) -> Value<'e> {
        let (host, length) = crate::typed::host_method::<T, F, M>(ctx, name, *self, what, f);
        Value::new(ctx.enter(false, |_| tsundere_core::host::function(name, length, host)))
    }

    /// Defines a method on the prototype.
    fn define(&self, ctx: &Context<'_>, key: &Handle, m: &Value<'_>) {
        let proto = self.prototype(ctx);
        // A fresh prototype accepts it; what could fail is dropped.
        ctx.enter(false, |cx| {
            let _ = crate::shared::define_value(cx, proto.handle(), key, m.handle(), false).map_err(|t| drop(cx.catch(t)));
        });
    }

    /// A method on the prototype that takes its arguments as they are
    /// ([`Context::function_untyped`]): `f` gets the context, the instance's `T` and the
    /// arguments. Called on anything but an instance it throws a TypeError.
    pub fn method_untyped<F>(&self, ctx: &Context<'_>, name: impl Key, length: u8, f: F)
    where
        F: for<'a> Fn(&Context<'a>, &T, &[Value<'a>]) -> Result<Value<'a>, Value<'a>> + 'static,
    {
        let class = *self;
        let Some((key, name)) = key_and_text(ctx, name) else { return };
        let what = format!("{name} called on an object that is not an instance of its class");
        let m = ctx.function_untyped(&name, length, move |ctx, this, args| {
            // The instance is held for the call, so that its `T` lives through whatever the
            // method runs.
            let this = this.clone();
            let Some(t) = this.downcast(class) else { return ctx.throw(ErrorKind::Type, &what) };
            f(ctx, t, args)
        });
        self.define(ctx, &key, &m);
    }

    /// A getter on the prototype that makes its value itself: `f` gets the context and the
    /// instance's `T`.
    pub fn getter_untyped<F>(&self, ctx: &Context<'_>, name: impl Key, f: F)
    where
        F: for<'a> Fn(&Context<'a>, &T) -> Result<Value<'a>, Value<'a>> + 'static,
    {
        let class = *self;
        let Some((key, name)) = key_and_text(ctx, name) else { return };
        let what = format!("the getter of {name} called on an object that is not an instance of its class");
        let g = ctx.function_untyped(&name, 0, move |ctx, this, _| {
            let this = this.clone();
            let Some(t) = this.downcast(class) else { return ctx.throw(ErrorKind::Type, &what) };
            f(ctx, t)
        });
        self.accessor(ctx, &key, Some(&g), None);
    }

    /// A setter on the prototype that takes the value written as it is.
    pub fn setter_untyped<F>(&self, ctx: &Context<'_>, name: impl Key, f: F)
    where
        F: for<'a> Fn(&Context<'a>, &T, &Value<'a>) -> Result<(), Value<'a>> + 'static,
    {
        let class = *self;
        let Some((key, name)) = key_and_text(ctx, name) else { return };
        let what = format!("the setter of {name} called on an object that is not an instance of its class");
        let s = ctx.function_untyped(&name, 1, move |ctx, this, args| {
            let this = this.clone();
            let Some(t) = this.downcast(class) else { return ctx.throw(ErrorKind::Type, &what) };
            f(ctx, t, args.first().unwrap_or(&Value::undefined())).map(|()| Value::undefined())
        });
        self.accessor(ctx, &key, None, Some(&s));
    }

    fn accessor(&self, ctx: &Context<'_>, key: &Handle, get: Option<&Value<'_>>, set: Option<&Value<'_>>) {
        let proto = self.prototype(ctx);
        // A fresh prototype accepts it; what could fail is dropped.
        ctx.enter(false, |cx| {
            let _ = crate::shared::define_accessor(cx, proto.handle(), key, get.map(Value::handle), set.map(Value::handle), false).map_err(|t| drop(cx.catch(t)));
        });
    }
}

/// A key as a property key value, and its text for a function's `name` (`[description]` of a
/// symbol); `None` for a name too long to be a string.
fn key_and_text(ctx: &Context<'_>, key: impl Key) -> Option<(Handle, String)> {
    ctx.enter(false, |cx| {
        let k = key.key().handle(cx).map_err(|t| drop(cx.catch(t))).ok()?;
        let text = if k.is_symbol() {
            let d = cx.symbol_description(&k);
            format!("[{}]", if d.is_string() { cx.to_rust_string(&d).unwrap_or_default() } else { String::new() })
        } else {
            cx.to_rust_string(&k).map_err(|t| drop(cx.catch(t))).ok()?
        };
        Some((k, text))
    })
}
