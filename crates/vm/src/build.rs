//! A whole value made in one entry into the engine: [`Context::build`] and its [`Builder`], the
//! mirror of [`Value::walk`](crate::Value::walk).
//!
//! The builder keeps what it made on stacks of its own (`Parts`): the values of the arrays and
//! objects that are open, each container's from where it began, and the names of the open
//! objects' members. A container is made when it ends, at once: an array of its elements (one
//! allocation, `host::array_take`), an object of its members in the shape of its names (one
//! cell, `host::object_in`), so that no object grows property by property. The shape of a list
//! of names is found once and kept (`Literals`), so the next object of the same names, in this
//! build or a later one, goes straight to its cell.

use core::marker::PhantomData;
use tsundere_core::host::{self, Literal};
use tsundere_core::native::{Cx, Handle, Name as Atom, Throw};

use crate::engine::{BUILD, Inner, bar, unbar};
use crate::{Context, ErrorKind, Exception, Name, TypedArrayKind, Value, shared};

/// What a build works with, kept by the engine between builds so that a small build allocates
/// nothing but its values (`Inner::building`). The stacks are empty between builds.
#[derive(Default)]
pub(crate) struct Parts {
    /// The values of the open containers, innermost last; the top value once it is made.
    values: Vec<Handle>,
    /// The names of the open objects' members, innermost last.
    names: Vec<Atom>,
    /// The open containers, innermost last.
    frames: Vec<Frame>,
    literals: Literals,
}

impl Parts {
    /// What an ended build left: nothing, whatever it made (a build abandoned midway).
    fn clear(&mut self) {
        self.values.clear();
        self.names.clear();
        self.frames.clear();
    }
}

/// An open container.
#[derive(Clone, Copy)]
struct Frame {
    object: bool,
    /// Where its values start in `Parts::values`.
    values: usize,
    /// Where its names start in `Parts::names` (an object's).
    names: usize,
    /// The hash of its names so far (`mix`), from the build's seed.
    hash: u64,
}

/// What the next event may be.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Expect {
    /// The value, nothing made yet.
    Top,
    /// Nothing: the value is made.
    Done,
    /// An array's element or its end.
    Element,
    /// An object's next name or its end.
    Name,
    /// The value of the name just given.
    Member,
    /// Nothing: the build failed.
    Failed,
}

/// Why a build failed, as the builder records it.
enum Failure {
    /// What the engine threw, caught.
    Thrown(Handle),
    Misplaced(&'static str),
    TooDeep,
}

/// What `Builder::finish` ends with: the value, or why there is none.
enum Ending<E> {
    Failed(Failure),
    Stopped(E),
}

/// The builder of a value: what the driver of [`Context::build`] gives its events to. Each event
/// is a value, or the start or the end of a container, in the order the value is written: a
/// value that is no container is one event ([`number`](Builder::number),
/// [`string`](Builder::string), ...); an array is [`array`](Builder::array), its elements, then
/// [`end`](Builder::end); an object is [`object`](Builder::object), each member as a
/// [`key`](Builder::key) and its value, then `end`. When the driver returns, the events have made
/// one value, which `build` returns. The names are [`Visit`](crate::Visit)'s where they
/// correspond: the events a walk of data gives, handed to a builder, make a copy of it.
///
/// An event that fails (out of place, a string past the longest, JSON text that is none) returns
/// [`BuildFailed`]; the build is over then, every later event fails the same way, and `build`
/// returns why ([`BuildError`]). A driver passes it on with `?`.
///
/// Objects are made as an object literal makes them: their members are defined, not set (no
/// setter of `Object.prototype` runs; `__proto__` is a member as any other), a name given twice
/// keeps the first one's place and the last one's value. Every element of an array is given (no
/// holes).
pub struct Builder<'b, 'e> {
    cx: &'b mut Cx,
    parts: &'b mut Parts,
    expect: Expect,
    failure: Option<Failure>,
    /// The most containers open at once.
    depth: usize,
    /// The context, which the literals are kept by.
    context: u32,
    /// What the hash of an object's names starts from: the context's.
    seed: u64,
    _engine: PhantomData<&'e Inner>,
}

/// The event failed, and with it the build: [`Context::build`] returns why ([`BuildError`]).
/// What a builder's events return, for the driver to pass on with `?`: a driver's own error type
/// converts it (`impl From<BuildFailed> for MyError`), and a `Box<dyn std::error::Error>` takes it
/// as it is.
#[derive(Debug, PartialEq, Eq)]
pub struct BuildFailed(());

impl core::fmt::Display for BuildFailed {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("the build failed (its `BuildError` says why)")
    }
}

impl std::error::Error for BuildFailed {}

/// Why [`Context::build`] made no value.
#[derive(Debug)]
pub enum BuildError<'e, E> {
    /// What the engine threw at an event: the SyntaxError of JSON text that is none, a RangeError
    /// for a string, bytes or an array past the longest the engine has, or bytes that are no whole
    /// number of a typed array's elements.
    Thrown(Exception<'e>),
    /// The events do not make one value: an event where it cannot be (a value where an object's
    /// name is due, a name outside an object, an `end` with nothing begun, a second value after
    /// the whole one), or the driver returned before the value was whole (or made none). What is
    /// wrong, for a person.
    Misplaced(&'static str),
    /// Containers nested past the build's limit ([`Builder::limit_depth`]).
    TooDeep,
    /// What the driver returned when no event had failed.
    Stopped(E),
}

/// The keys of objects past which a build makes no literal (`host::OBJECT_OF_MAX`): their
/// members are defined one by one, as the engine makes a table of a large object.
const LITERAL_MAX: usize = host::OBJECT_OF_MAX;

/// The most room an array's length hint reserves at once: a hint is the driver's, and a buffer
/// that lies about a count must not reserve gigabytes.
const RESERVE: u32 = 1 << 16;

impl<'b, 'e> Builder<'b, 'e> {
    /// How deep containers may nest in a build unless the driver says otherwise
    /// ([`limit_depth`](Builder::limit_depth)): 128 levels, above what a host's data has, and
    /// below what the engine's recursive readers take within the default stack budget in any
    /// build, an unoptimized one's frames included ([`Value::walk`](crate::Value::walk) about
    /// 900 levels optimized and 180 unoptimized, `JSON.stringify` about 440 and 250).
    pub const DEPTH: usize = 128;

    fn new(cx: &'b mut Cx, parts: &'b mut Parts, context: u32) -> Builder<'b, 'e> {
        Builder { cx, parts, expect: Expect::Top, failure: None, depth: Builder::DEPTH, context, seed: mix(0x9E37_79B9_7F4A_7C15, context as u64), _engine: PhantomData }
    }

    /// How deep containers may nest in the rest of this build ([`DEPTH`](Builder::DEPTH) unless
    /// set): an array or an object begun inside `levels` open ones fails the build
    /// ([`BuildError::TooDeep`]). The builder itself has no other bound (it keeps its stacks on
    /// the heap, not the native stack); the limit is for what reads the value later, and for a
    /// buffer that nests without end.
    pub fn limit_depth(&mut self, levels: usize) {
        self.depth = levels;
    }

    /// The property name `text`, interned ([`Context::name`], which cannot be called during a
    /// build): for a driver that meets a name's text once and refers to it again by number, as a
    /// packed format does. Names are never freed.
    pub fn name(&mut self, text: &str) -> Name {
        Name(self.cx.name(text))
    }

    /// Whether the events have made the whole value (and so the driver may return).
    pub fn is_done(&self) -> bool {
        self.expect == Expect::Done
    }

    // --- values

    /// `undefined`.
    #[inline]
    pub fn undefined(&mut self) -> Result<(), BuildFailed> {
        self.leaf(Handle::undefined())
    }

    /// `null`.
    #[inline]
    pub fn null(&mut self) -> Result<(), BuildFailed> {
        self.leaf(Handle::null())
    }

    /// A boolean.
    #[inline]
    pub fn bool(&mut self, b: bool) -> Result<(), BuildFailed> {
        self.leaf(Handle::bool(b))
    }

    /// A number.
    #[inline]
    pub fn number(&mut self, x: f64) -> Result<(), BuildFailed> {
        self.leaf(Handle::number(x))
    }

    /// A number that is an int32 (what a format that keeps integers apart has).
    #[inline]
    pub fn int(&mut self, i: i32) -> Result<(), BuildFailed> {
        self.leaf(Handle::int(i))
    }

    /// A string of this text (copied). Fails past the engine's longest string (a RangeError).
    pub fn string(&mut self, text: &str) -> Result<(), BuildFailed> {
        self.place()?;
        let made = self.cx.string(text);
        self.made(made)
    }

    /// A typed array of `kind` over a copy of `bytes` (in the machine's byte order), or with
    /// `None` an ArrayBuffer of them: what [`Visit::Bytes`](crate::Visit::Bytes) reads. Fails for
    /// bytes that are not a whole number of elements, or past the longest buffer (a RangeError).
    pub fn bytes(&mut self, kind: Option<TypedArrayKind>, bytes: &[u8]) -> Result<(), BuildFailed> {
        self.place()?;
        let made = match kind {
            Some(kind) => shared::typed_array(self.cx, kind, bytes),
            None => shared::array_buffer(self.cx, bytes),
        };
        self.made(made)
    }

    /// A value that exists already (one more owner of it): a function, an object JS made, a value
    /// a [`Persistent`](crate::Persistent) keeps (taken back during the build, which needs no
    /// entry: `Persistent::get`, `with`, `from_raw`). The same value may be given any number of
    /// times, in any places.
    #[inline]
    pub fn value(&mut self, v: &Value<'e>) -> Result<(), BuildFailed> {
        self.leaf(v.handle().clone())
    }

    /// A new error of `kind` with `message`, not thrown: what [`Context::error`] makes.
    pub fn error(&mut self, kind: ErrorKind, message: &str) -> Result<(), BuildFailed> {
        self.place()?;
        let made = self.cx.new_error(shared::error_kind(kind), message);
        self.made(made)
    }

    /// The value of JSON text, parsed in place by the engine's own `JSON.parse` (the only part of
    /// a build that runs a builtin; it runs no JS). Text that is no JSON fails the build with the
    /// SyntaxError `JSON.parse` throws. The text's own nesting is the parser's, bounded by the
    /// native stack's budget, not by [`limit_depth`](Builder::limit_depth).
    pub fn json(&mut self, text: &str) -> Result<(), BuildFailed> {
        self.place()?;
        let made = match self.cx.string(text) {
            Ok(text) => shared::json_parse(self.cx, &text),
            Err(t) => Err(t),
        };
        self.made(made)
    }

    // --- containers

    /// Begins an array: its elements follow, then [`end`](Builder::end). `len_hint` is how many
    /// the driver expects, which reserves room for them (none is checked: an array has the
    /// elements given).
    pub fn array(&mut self, len_hint: u32) -> Result<(), BuildFailed> {
        self.open(false)?;
        self.parts.values.reserve(len_hint.min(RESERVE) as usize);
        Ok(())
    }

    /// Begins an object: its members follow, each a [`key`](Builder::key) (or
    /// [`key_str`](Builder::key_str)) and its value, then [`end`](Builder::end).
    pub fn object(&mut self) -> Result<(), BuildFailed> {
        self.open(true)
    }

    /// The name of the member whose value comes next, interned once ([`Context::name`],
    /// [`name`](Builder::name)): objects of the same names in the same order share their shape,
    /// which is found once (in this build or an earlier one) and then costs nothing.
    #[inline]
    pub fn key(&mut self, name: Name) -> Result<(), BuildFailed> {
        if self.expect != Expect::Name {
            return self.key_misplaced();
        }
        let Some(f) = self.parts.frames.last_mut() else { unreachable!("a name expected with no object open") };
        f.hash = mix(f.hash, name.0.atom() as u64);
        self.parts.names.push(name.0);
        self.expect = Expect::Member;
        Ok(())
    }

    /// [`key`](Builder::key) by its text, which is interned (looked up each time, and kept for
    /// good the first time: names are never freed).
    pub fn key_str(&mut self, text: &str) -> Result<(), BuildFailed> {
        if self.expect != Expect::Name {
            return self.key_misplaced();
        }
        let name = self.cx.name(text);
        self.key(Name(name))
    }

    /// Ends the array or the object last begun, which is made now.
    pub fn end(&mut self) -> Result<(), BuildFailed> {
        let made = match self.expect {
            Expect::Element => self.end_array(),
            Expect::Name => self.end_object(),
            Expect::Member => return self.misplaced("an object's end where the value of its last name is due"),
            Expect::Top | Expect::Done => return self.misplaced("an end with no array or object begun"),
            Expect::Failed => return Err(BuildFailed(())),
        };
        let made = match made {
            Ok(v) => v,
            Err(t) => return self.thrown(t),
        };
        self.expect = match self.parts.frames.last() {
            None => Expect::Done,
            Some(f) if f.object => Expect::Name,
            Some(_) => Expect::Element,
        };
        self.parts.values.push(made);
        Ok(())
    }

    // --- the work

    /// A value takes the place the events have come to: the state after it.
    #[inline]
    fn place(&mut self) -> Result<(), BuildFailed> {
        self.expect = match self.expect {
            Expect::Element => return Ok(()),
            Expect::Member => Expect::Name,
            Expect::Top => Expect::Done,
            Expect::Name => return self.misplaced("a value where an object's next name or its end is due"),
            Expect::Done => return self.misplaced("a value after the whole one"),
            Expect::Failed => return Err(BuildFailed(())),
        };
        Ok(())
    }

    #[inline]
    fn leaf(&mut self, v: Handle) -> Result<(), BuildFailed> {
        self.place()?;
        self.parts.values.push(v);
        Ok(())
    }

    /// The value an event made, in the place `place` took, or what making it threw.
    #[inline]
    fn made(&mut self, made: Result<Handle, Throw>) -> Result<(), BuildFailed> {
        match made {
            Ok(v) => {
                self.parts.values.push(v);
                Ok(())
            }
            Err(t) => self.thrown(t),
        }
    }

    fn open(&mut self, object: bool) -> Result<(), BuildFailed> {
        self.place()?;
        if self.parts.frames.len() >= self.depth {
            return self.fail(Failure::TooDeep);
        }
        self.parts.frames.push(Frame { object, values: self.parts.values.len(), names: self.parts.names.len(), hash: self.seed });
        self.expect = if object { Expect::Name } else { Expect::Element };
        Ok(())
    }

    fn end_array(&mut self) -> Result<Handle, Throw> {
        let Some(f) = self.parts.frames.pop() else { unreachable!("an element expected with no array open") };
        match host::array_take(&mut self.parts.values, f.values) {
            Some(a) => Ok(a),
            None => Err(self.cx.range_error("Invalid array length")),
        }
    }

    fn end_object(&mut self) -> Result<Handle, Throw> {
        let Some(f) = self.parts.frames.pop() else { unreachable!("a name expected with no object open") };
        let parts = &mut *self.parts;
        let names = &parts.names[f.names..];
        let made = if names.len() <= LITERAL_MAX {
            let hash = f.hash | 1;
            let literal = match parts.literals.find(self.context, hash, names) {
                Some(l) => Some(l),
                None => {
                    let l = host::literal(names);
                    if let Some(l) = l {
                        parts.literals.keep(self.context, hash, names, l);
                    }
                    l
                }
            };
            match literal {
                // SAFETY: a literal of this context, made in it (now or by an earlier build: a
                // context that can be entered has its shapes).
                Some(l) => Ok(unsafe { host::object_in(l, parts.values.drain(f.values..)) }),
                None => Ok(once_each(&mut parts.values, &parts.names, f)),
            }
        } else {
            defined(self.cx, &mut parts.values, &parts.names, f)
        };
        self.parts.names.truncate(f.names);
        made
    }

    fn thrown(&mut self, t: Throw) -> Result<(), BuildFailed> {
        let v = self.cx.catch(t);
        self.fail(Failure::Thrown(v))
    }

    fn misplaced(&mut self, what: &'static str) -> Result<(), BuildFailed> {
        self.fail(Failure::Misplaced(what))
    }

    #[cold]
    fn key_misplaced(&mut self) -> Result<(), BuildFailed> {
        match self.expect {
            Expect::Failed => Err(BuildFailed(())),
            Expect::Member => self.misplaced("a name where the value of the name before is due"),
            _ => self.misplaced("a name outside an object"),
        }
    }

    /// The build is over: the first failure is the one `build` reports.
    #[cold]
    fn fail(&mut self, why: Failure) -> Result<(), BuildFailed> {
        if self.failure.is_none() {
            self.failure = Some(why);
        }
        self.expect = Expect::Failed;
        Err(BuildFailed(()))
    }

    /// The value, or why there is none, once the driver returned `ended`; the stacks emptied
    /// either way.
    fn finish<E>(mut self, ended: Result<(), E>) -> Result<Handle, Ending<E>> {
        let r = match (self.failure.take(), ended) {
            (Some(why), _) => Err(Ending::Failed(why)),
            (None, Err(e)) => Err(Ending::Stopped(e)),
            (None, Ok(())) => match self.expect {
                Expect::Done => Ok(self.parts.values.pop().expect("the whole value")),
                Expect::Top => Err(Ending::Failed(Failure::Misplaced("no value was built"))),
                _ => Err(Ending::Failed(Failure::Misplaced("the events ended inside an array or an object"))),
            },
        };
        self.parts.clear();
        r
    }
}

/// An object of members whose names repeat (no literal has them): each name once, in the place
/// of its first appearance, with the value of its last, as a literal keeps them.
#[cold]
fn once_each(values: &mut Vec<Handle>, names: &[Atom], f: Frame) -> Handle {
    let mut kept: Vec<Atom> = Vec::new();
    let mut slots: Vec<Handle> = Vec::new();
    for (name, v) in names[f.names..].iter().zip(values.drain(f.values..)) {
        match kept.iter().position(|k| k == name) {
            Some(i) => slots[i] = v,
            None => {
                kept.push(*name);
                slots.push(v);
            }
        }
    }
    let literal = host::literal(&kept).expect("names once each, as many as a literal has");
    // SAFETY: made in the current context just now.
    unsafe { host::object_in(literal, slots.into_iter()) }
}

/// An object of more members than a literal has: defined one by one (the engine makes a table of
/// it), a name given twice redefined in its place.
#[cold]
fn defined(cx: &mut Cx, values: &mut Vec<Handle>, names: &[Atom], f: Frame) -> Result<Handle, Throw> {
    let o = cx.object();
    for (name, v) in names[f.names..].iter().zip(values.drain(f.values..)) {
        let key = cx.name_key(*name);
        cx.create_data_property(&o, &key, &v)?;
    }
    Ok(o)
}

/// One step of the hash of a list of names (FxHash's): cheap enough for every name of every
/// object built.
#[inline(always)]
fn mix(h: u64, x: u64) -> u64 {
    (h.rotate_left(5) ^ x).wrapping_mul(0x51_7C_C1_B7_27_22_0A_95)
}

/// The literals of the lists of names objects were built with, by context and names: the shape
/// the next object of the same names gets with no walk of the shape tree (`host::literal`).
///
/// A table of `SLOTS` places, open addressing; it holds `MOST` lists at most, and the next one
/// starts it over (empty, filled again by the builds that follow). A literal is good for as long
/// as its context can be entered (`host::Literal`), and a context's number is never another's:
/// what a dropped context left is never found again, and goes when the table starts over or the
/// engine is dropped.
#[derive(Default)]
pub(crate) struct Literals {
    slots: Vec<Slot>,
    used: usize,
}

struct Slot {
    /// 0 for a free place.
    hash: u64,
    context: u32,
    names: Box<[Atom]>,
    literal: Option<Literal>,
}

const SLOTS: usize = 1024;
const MOST: usize = SLOTS / 2;

impl Literals {
    #[inline]
    fn find(&self, context: u32, hash: u64, names: &[Atom]) -> Option<Literal> {
        if self.slots.is_empty() {
            return None;
        }
        let mask = SLOTS - 1;
        let mut i = place(hash);
        loop {
            let s = &self.slots[i];
            if s.hash == 0 {
                return None;
            }
            if s.hash == hash && s.context == context && *s.names == *names {
                return s.literal;
            }
            i = (i + 1) & mask;
        }
    }

    #[cold]
    fn keep(&mut self, context: u32, hash: u64, names: &[Atom], literal: Literal) {
        if self.slots.is_empty() || self.used == MOST {
            self.slots = (0..SLOTS).map(|_| Slot { hash: 0, context: 0, names: Box::new([]), literal: None }).collect();
            self.used = 0;
        }
        let mut i = place(hash);
        while self.slots[i].hash != 0 {
            i = (i + 1) & (SLOTS - 1);
        }
        self.slots[i] = Slot { hash, context, names: names.into(), literal: Some(literal) };
        self.used += 1;
    }
}

/// The first place a hash probes.
#[inline(always)]
fn place(hash: u64) -> usize {
    (hash ^ hash >> 29) as usize & (SLOTS - 1)
}

/// Takes back the bar on entries a build's driver runs under, also when it panics.
struct Unbar;

impl Drop for Unbar {
    fn drop(&mut self) {
        unbar(BUILD);
    }
}

impl<'e> Context<'e> {
    /// Builds a whole value in one entry into the engine, from the events `driver` gives the
    /// [`Builder`]: the mirror of [`Value::walk`](crate::Value::walk), for a host that has a value
    /// in a form of its own (a tree of its data, a packed buffer) and wants it as JS. The driver
    /// is any code: a loop over a buffer's bytes as well as a recursive walk of the host's tree.
    ///
    /// No JS runs during a build (the [`json`](Builder::json) event runs the engine's parser, no
    /// program's code), so the driver may hold borrows of the host's data throughout. It must
    /// not enter the engine meanwhile: anything of a [`Context`] or an [`Engine`](crate::Engine)
    /// that enters it panics, as in a walk's visitor (what needs no entry is fine: what a
    /// [`Value`] is and holds, its text and bytes lent, a [`Persistent`](crate::Persistent) taken
    /// back). A build may run anywhere the host may enter the engine, in a native function too.
    ///
    /// The value comes back once the driver returned with the events whole. A failed event
    /// ([`BuildFailed`]), the driver's own `Err`, or events that end before the value is whole
    /// make none ([`BuildError`]); what the build had made is released then.
    ///
    /// The shape a list of names leads to ([`Builder::key`]) is kept by the engine for the next
    /// object of the same names, in this build or a later one: by context, for as long as the
    /// engine lives, up to 512 lists, past which the table starts over (and fills again as builds
    /// meet their names). A context dropped leaves nothing that can be found again.
    ///
    /// C code on the same VM (the `interop` feature) is under the same rule as the driver: no
    /// call of the C API while a build runs. Nothing checks it there.
    ///
    /// ```
    /// # use tsundere_vm::{BuildFailed, Engine};
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let engine = Engine::new()?;
    /// let ctx = engine.context();
    /// let (id, tags) = (ctx.name("id"), ctx.name("tags"));
    /// let v = ctx
    ///     .build(|b| -> Result<(), BuildFailed> {
    ///         b.object()?;
    ///         b.key(id)?;
    ///         b.int(7)?;
    ///         b.key(tags)?;
    ///         b.array(2)?;
    ///         for tag in ["a", "b"] {
    ///             b.string(tag)?;
    ///         }
    ///         b.end()?;
    ///         b.end()
    ///     })
    ///     .map_err(|e| format!("{e:?}"))?;
    /// assert_eq!(v.to_json(&ctx)?.as_deref(), Some(r#"{"id":7,"tags":["a","b"]}"#));
    /// # Ok(())
    /// # }
    /// ```
    pub fn build<E, F>(&self, driver: F) -> Result<Value<'e>, BuildError<'e, E>>
    where
        F: FnOnce(&mut Builder<'_, 'e>) -> Result<(), E>,
    {
        self.inner.check(false);
        let mut parts = core::mem::take(&mut *self.inner.building.borrow_mut());
        let r = self.enter(false, |cx| {
            let mut b = Builder::new(cx, &mut parts, self.id);
            let ended = {
                bar(BUILD);
                let _unbar = Unbar;
                driver(&mut b)
            };
            match b.finish(ended) {
                Ok(v) => Ok(Value::new(v)),
                Err(Ending::Failed(Failure::Thrown(v))) => {
                    let (text, message, stack) = crate::engine::caught(cx, &v);
                    Err(BuildError::Thrown(Exception::new(Value::new(v), text, message, stack)))
                }
                Err(Ending::Failed(Failure::Misplaced(what))) => Err(BuildError::Misplaced(what)),
                Err(Ending::Failed(Failure::TooDeep)) => Err(BuildError::TooDeep),
                Err(Ending::Stopped(e)) => Err(BuildError::Stopped(e)),
            }
        });
        *self.inner.building.borrow_mut() = parts;
        r
    }
}
