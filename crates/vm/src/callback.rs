//! A JS function kept for later calls: [`Callback`].

use core::marker::PhantomData;

use tsundere_core::host::{TypeDesc, TypeKind};

use crate::typed::{Bad, Call, Empty, FromJs, IntoJs, NoRaw, Param, kind_word};
use crate::{Context, ContextId, ErrorKind, Exception, Persistent, Value};

/// A JS function the host keeps to call later (a listener, a frame callback, a promise's
/// settler), with the types of its arguments `A` (a tuple: `(f64,)`, `(u32, &str)`... of
/// [`IntoJs`] types) and of its result `R` (a [`FromJs`]: `()` takes any result and ignores it).
/// It keeps the function alive (a [`Persistent`]) and the context it was made in.
///
/// [`call`](Callback::call) does not call a function of a context the host has dropped since: it
/// answers [`CallError::ContextGone`], so a host's queue drops a late callback quietly after a
/// project swap and reports the other errors. It is `'static`, and goes where a number goes
/// ([`into_raw`](Callback::into_raw)). As a typed function's parameter it takes a function (a
/// TypeError for any other value).
///
/// ```
/// use std::{cell::RefCell, rc::Rc};
/// use tsundere_vm::{CallError, Callback, Engine};
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// let engine = Engine::new()?;
/// let shell = engine.context();
/// let project = engine.context();
/// let ticks: Rc<RefCell<Vec<Callback<(f64,), f64>>>> = Rc::default();
/// let keep = ticks.clone();
/// let on_tick = project.function("onTick", move |f: Callback<(f64,), f64>| keep.borrow_mut().push(f));
/// project.global().set(&project, "onTick", on_tick)?;
/// project.eval("onTick((dt) => dt * 2);", "project.js")?;
/// assert_eq!(ticks.borrow()[0].call(&shell, (8.0,)).ok(), Some(16.0));
/// // The project is swapped out: its callback is not called.
/// drop(project);
/// assert!(matches!(ticks.borrow()[0].call(&shell, (8.0,)), Err(CallError::ContextGone)));
/// # Ok(())
/// # }
/// ```
pub struct Callback<A = (), R = ()> {
    f: Persistent,
    context: Option<ContextId>,
    _t: PhantomData<fn(A) -> R>,
}

/// Why a [`Callback`] gave no result.
pub enum CallError<'e> {
    /// The function's context has been dropped: it was not called (a late callback).
    ContextGone,
    /// It threw (what), or an argument or its result did not convert (a TypeError naming it).
    Threw(Exception<'e>),
}

impl core::fmt::Debug for CallError<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            CallError::ContextGone => f.write_str("ContextGone"),
            CallError::Threw(e) => f.debug_tuple("Threw").field(e).finish(),
        }
    }
}

impl core::fmt::Display for CallError<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            CallError::ContextGone => f.write_str("the callback's context has been dropped: it was not called"),
            CallError::Threw(e) => write!(f, "Uncaught {e}"),
        }
    }
}

impl<'e> From<Exception<'e>> for CallError<'e> {
    fn from(e: Exception<'e>) -> CallError<'e> {
        CallError::Threw(e)
    }
}

/// The arguments of a [`Callback`]'s call: `()`, or a tuple of [`IntoJs`] values (up to eight).
pub trait CallArgs<'e> {
    /// Runs `f` with the arguments made into values, or gives back what making one threw.
    #[doc(hidden)]
    fn with_values<T>(self, ctx: &Context<'e>, f: impl FnOnce(&[Value<'e>]) -> T) -> Result<T, Value<'e>>;
}

impl<'e> CallArgs<'e> for () {
    #[inline]
    fn with_values<T>(self, _: &Context<'e>, f: impl FnOnce(&[Value<'e>]) -> T) -> Result<T, Value<'e>> {
        Ok(f(&[]))
    }
}

macro_rules! call_args {
    ($($a:ident $x:ident),+) => {
        impl<'e, $($a: IntoJs<'e>),+> CallArgs<'e> for ($($a,)+) {
            #[inline]
            fn with_values<T>(self, ctx: &Context<'e>, f: impl FnOnce(&[Value<'e>]) -> T) -> Result<T, Value<'e>> {
                let ($($x,)+) = self;
                let values = [$($x.into_js(ctx)?),+];
                Ok(f(&values))
            }
        }
    };
}

call_args!(A a);
call_args!(A a, B b);
call_args!(A a, B b, C c);
call_args!(A a, B b, C c, D d);
call_args!(A a, B b, C c, D d, E e);
call_args!(A a, B b, C c, D d, E e, F f);
call_args!(A a, B b, C c, D d, E e, F f, G g);
call_args!(A a, B b, C c, D d, E e, F f, G g, H h);

impl<A, R> Callback<A, R> {
    /// Keeps `f` as a callback; `None` when it is no function.
    pub fn new<'e>(ctx: &Context<'e>, f: &Value<'e>) -> Option<Callback<A, R>> {
        f.is_function().then(|| Callback { f: ctx.persist(f), context: f.context_id(), _t: PhantomData })
    }

    /// Calls the function with `this` undefined and these arguments, and converts its result by
    /// `R`'s rule. A function of a context the host has dropped is not called:
    /// [`CallError::ContextGone`]. What it throws, or a result that does not convert, is
    /// [`CallError::Threw`]. It runs in its own context, as [`Value::call`] has it.
    pub fn call<'e>(&self, ctx: &Context<'e>, args: A) -> Result<R, CallError<'e>>
    where
        A: CallArgs<'e>,
        R: FromJs<'e>,
    {
        // The context it was made in, checked once (what `Value::call` checks of the value).
        if let Some(id) = self.context
            && ctx.is_freed(id.0)
        {
            return Err(CallError::ContextGone);
        }
        let result = self.f.with(ctx, |f| {
            args.with_values(ctx, |a| ctx.attempt(true, |cx| cx.call(f.handle(), &tsundere_core::native::Handle::undefined(), Value::handles(a))))
        });
        let v = match result {
            Ok(Ok(v)) => Value::new(v),
            Ok(Err(e)) => return Err(CallError::Threw(e)),
            Err(thrown) => return Err(CallError::Threw(ctx.exception(thrown.into_handle()))),
        };
        R::from_js(ctx, &v).map_err(|bad| CallError::Threw(refused(ctx, &v, bad)))
    }

    /// The context the function was made in; `None` for a native function, which runs wherever
    /// it is called.
    pub fn context_id(&self) -> Option<ContextId> {
        self.context
    }

    /// Whether a call would run it: its context is still the host's.
    pub fn is_live(&self, ctx: &Context<'_>) -> bool {
        self.context.is_none_or(|id| ctx.is_live(id))
    }

    /// The function.
    pub fn value<'e>(&self, ctx: &Context<'e>) -> Value<'e> {
        self.f.get(ctx)
    }

    /// The kept value it is.
    pub fn into_persistent(self) -> Persistent {
        self.f
    }

    /// The callback as a number ([`Persistent::into_raw`]), for a host that keeps it where only a
    /// number goes; [`from_raw`](Callback::from_raw) takes it back.
    pub fn into_raw(self, ctx: &Context<'_>) -> u64 {
        self.f.into_raw(ctx)
    }

    /// The callback a number of [`into_raw`](Callback::into_raw) is (or of `Persistent::into_raw`
    /// of a function), taken back: `None` for a number that names nothing, and for one whose
    /// value is no function (released then).
    pub fn from_raw(ctx: &Context<'_>, raw: u64) -> Option<Callback<A, R>> {
        let f = Persistent::from_raw(ctx, raw)?;
        let (function, context) = f.with(ctx, |v| (v.is_function(), v.context_id()));
        function.then_some(Callback { f, context, _t: PhantomData })
    }
}

impl<A, R> core::fmt::Debug for Callback<A, R> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Callback").field("f", &self.f).field("context", &self.context).finish()
    }
}

/// A callback's result that did not convert, as the exception of its call.
#[cold]
fn refused<'e>(ctx: &Context<'e>, v: &Value<'e>, bad: Bad<'e>) -> Exception<'e> {
    let message = match bad {
        Bad::Threw(e) => return ctx.exception(e.into_handle()),
        Bad::Not(what) => format!("a callback's result is {}, not {what}", kind_word(v)),
        Bad::NotA(what) => format!("a callback's result is {}, not a {what}", kind_word(v)),
        Bad::Shared | Bad::Unaligned => "a callback's result did not convert".to_string(),
    };
    ctx.exception(ctx.error(ErrorKind::Type, &message).into_handle())
}

impl<A, R> Param for Callback<A, R> {
    type Item<'a> = Callback<A, R>;
    type Hold<'e> = Option<Callback<A, R>>;
    type Raw = NoRaw;
    const TYPE: TypeDesc = TypeDesc::of(TypeKind::Callback);
    const RAW: bool = false;
    fn hold<'e>(call: &Call<'_, 'e>, v: &Value<'e>, _: usize) -> Result<Self::Hold<'e>, Bad<'e>> {
        Callback::new(call.ctx, v).map(Some).ok_or(Bad::Not("a function"))
    }
    fn lend<'a, 'e: 'a>(hold: &'a mut Self::Hold<'e>, _: &'a Call<'a, 'e>) -> Result<Callback<A, R>, Bad<'e>> {
        Ok(hold.take().expect("a parameter lent once"))
    }
    fn from_raw(raw: NoRaw) -> Callback<A, R> {
        match raw {}
    }
}

impl<'e, A, R> FromJs<'e> for Callback<A, R> {
    fn from_js(ctx: &Context<'e>, v: &Value<'e>) -> Result<Callback<A, R>, Bad<'e>> {
        Callback::new(ctx, v).ok_or(Bad::Not("a function"))
    }
}

impl<'a, A, R> IntoJs<'a> for Callback<A, R> {
    const TYPE: TypeDesc = TypeDesc::of(TypeKind::Made);
    const EMPTY: Empty = Empty::Undefined;
    const FALLIBLE: bool = false;
    const RAW: bool = false;
    const BORROWS: bool = false;
    type Raw = NoRaw;
    /// The function.
    fn into_js(self, ctx: &Context<'a>) -> Result<Value<'a>, Value<'a>> {
        Ok(self.f.get(ctx))
    }
    fn into_raw(self, _: &Context<'a>) -> Result<NoRaw, Value<'a>> {
        unreachable!("a result of no raw form")
    }
}
