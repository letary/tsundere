//! Why something did not compile, load or run: [`Error`], and the JS exception one carries,
//! [`Exception`].

use crate::{Context, Value};
use core::fmt;

/// Why a program did not compile, load or run, or why an engine could not be made.
///
/// A thrown value ([`Error::Thrown`]) is a [`Value`] of the engine, so an `Error` that holds one
/// lives no longer than its [`Engine`](crate::Engine): its text goes further, as
/// `e.to_string()` or as a `Box<dyn std::error::Error>`, which `?` converts it into (the text
/// with the stack). That is also why `Error` does not implement `std::error::Error` itself: it
/// could only for a `'static` engine.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum Error<'e> {
    /// The source does not compile: `<file>:<line>:<column>: <what>`.
    Compile(String),
    /// The bytes are not a program this engine runs: a bytecode file the reader or the verifier
    /// refuses (another version of the engine, a damaged or unsound file, a global this engine
    /// does not have), or text in a build without the `compiler` feature.
    Load(String),
    /// The program threw a value that nothing caught.
    Thrown(Exception<'e>),
    /// The program's host imports do not link to the context's bridges: it never started
    /// ([`Context::eval`], [`Context::link`] beforehand; [`Context::run`]'s exception says so by
    /// [`Exception::link_error`], and converts into this). Every problem, as a list
    /// ([`LinkError::problems`](crate::LinkError): each one's kind, bridge, function and line) and
    /// as text. Also a bridge's refusal of a function
    /// ([`Bridge::insert`](crate::Bridge::insert): one problem, [`ProblemKind::Refused`](crate::ProblemKind)).
    Link(crate::LinkError),
    /// [`Engine::new`](crate::Engine::new) while an engine exists (on any thread, the shared one
    /// included), or [`Engine::shared`](crate::Engine::shared) while an engine the host made
    /// lives: the engine's runtime state is the process's, so there is one at a time. Also for
    /// good after an engine was broken by an internal error ([`limits`](crate::limits),
    /// "Internal errors"): its state stays the process's.
    EngineExists,
}

impl fmt::Display for Error<'_> {
    /// The message a person reads. The alternate form (`{:#}`) adds a thrown error's stack on
    /// the lines after it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Compile(m) | Error::Load(m) => f.write_str(m),
            Error::Link(e) => e.fmt(f),
            Error::Thrown(e) if f.alternate() => write!(f, "Uncaught {e:#}"),
            Error::Thrown(e) => write!(f, "Uncaught {e}"),
            Error::EngineExists => f.write_str("an engine exists already: the engine's state is the process's, one engine at a time"),
        }
    }
}

impl<'e> Error<'e> {
    /// The error as a value to throw, made in `ctx`: the thrown value of [`Error::Thrown`]; a
    /// SyntaxError whose message is the text of [`Error::Compile`] or [`Error::Load`] (what the
    /// C API's `tsun_eval` throws for source that does not compile or a file it refuses); an
    /// `Error` of the text otherwise. What a native function throws on (`.map_err(|e|
    /// e.into_value(ctx))?`), or a host that reports both kinds the same way reads.
    pub fn into_value(self, ctx: &Context<'e>) -> Value<'e> {
        match self {
            Error::Thrown(e) => e.into_value(),
            Error::Compile(m) | Error::Load(m) => ctx.error(ErrorKind::Syntax, &m),
            e => ctx.error(ErrorKind::Error, &e.to_string()),
        }
    }
}

impl<'e> From<Exception<'e>> for Error<'e> {
    /// [`Error::Thrown`], or [`Error::Link`] for the exception of a program that did not link
    /// ([`Exception::link_error`]): what `?` makes of [`Context::run`]'s error.
    fn from(e: Exception<'e>) -> Error<'e> {
        match e.stack {
            Stack::Link(link) => Error::Link(*link),
            _ => Error::Thrown(e),
        }
    }
}

/// An error's text, detached from its engine: what `?` turns an [`Error`] or an [`Exception`]
/// into for a `Box<dyn std::error::Error>`. Its `Debug` is its text (what `main` prints).
struct Detached(String);

impl fmt::Display for Detached {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for Detached {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Detached {}

impl From<Error<'_>> for Box<dyn std::error::Error + Send + Sync> {
    /// The error's text with a thrown error's stack (`{:#}`).
    fn from(e: Error<'_>) -> Self {
        Box::new(Detached(format!("{e:#}")))
    }
}

impl From<Error<'_>> for Box<dyn std::error::Error> {
    /// The error's text with a thrown error's stack (`{:#}`).
    fn from(e: Error<'_>) -> Self {
        Box::new(Detached(format!("{e:#}")))
    }
}

impl From<Exception<'_>> for Box<dyn std::error::Error + Send + Sync> {
    /// `Uncaught ` and the exception's text with its stack (a program that did not link: the
    /// link's text, as [`Error::Link`]'s).
    fn from(e: Exception<'_>) -> Self {
        Error::from(e).into()
    }
}

impl From<Exception<'_>> for Box<dyn std::error::Error> {
    /// `Uncaught ` and the exception's text with its stack (a program that did not link: the
    /// link's text, as [`Error::Link`]'s).
    fn from(e: Exception<'_>) -> Self {
        Error::from(e).into()
    }
}

/// A value JS threw, as the host catches it: from a run, a call, a property's getter, a
/// conversion. What every operation that can run JS fails with.
///
/// Its texts are read when it is caught, with the engine at hand: [`message`](Exception::message),
/// [`stack`](Exception::stack) and its `Display`, which is the value's ToString (`Error: no`, as
/// an uncaught exception prints it; the alternate form `{:#}` adds the stack).
///
/// In a native function, `?` throws it on: it converts into the [`Value`] it carries, with the
/// stack it has.
#[derive(Clone)]
pub struct Exception<'e> {
    value: Value<'e>,
    text: String,
    message: String,
    stack: Stack,
}

/// An exception's stack, or that it is no exception of JS: the refusal of a late call
/// (`context_freed`), or a program that did not link (`link_error`, the problems boxed). One
/// field, the size of an `Option<String>` (the other variants live in its niche and beside it),
/// so that the `Result`s every operation returns stay as large as they were.
#[derive(Clone)]
enum Stack {
    Lines(String),
    None,
    Freed,
    Link(Box<crate::LinkError>),
}

impl<'e> Exception<'e> {
    pub(crate) fn new(value: Value<'e>, text: String, message: String, stack: Option<String>) -> Exception<'e> {
        Exception { value, text, message, stack: stack.map_or(Stack::None, Stack::Lines) }
    }

    /// The refusal of a call of a function of a freed context: `value` is the error made for it.
    pub(crate) fn freed(value: Value<'e>, text: String, message: String) -> Exception<'e> {
        Exception { value, text, message, stack: Stack::Freed }
    }

    /// The exception of a program that did not link ([`Context::run`]): `link`'s problems.
    pub(crate) fn not_linked(self, link: crate::LinkError) -> Exception<'e> {
        Exception { stack: Stack::Link(Box::new(link)), ..self }
    }

    /// Whether this is no exception of JS but the refusal of a late call: the host called or
    /// constructed ([`Value::call`], [`Value::construct`]) a JS function of a context it had
    /// freed ([`Context::is_live`]), and the function did not run. Its value is an `Error` whose
    /// message says so. What a host's queue of callbacks drops quietly after a project swap.
    /// Only the refusal itself: one a native function threw on, as JS's, is an exception of the
    /// call that ran it.
    pub fn context_freed(&self) -> bool {
        matches!(self.stack, Stack::Freed)
    }

    /// Whether this is no exception of JS but a program that never started: its host imports do
    /// not link to the context's bridges ([`Context::run`]). `Some` with every problem, as
    /// [`Context::link`] tells them beforehand; its value is the `Error` of their text
    /// ([`message`](Exception::message): `the program does not link to its host:` and a line
    /// each), a plain `Error` with no property added (no JS of the program saw it). `Error::from`
    /// of it is [`Error::Link`].
    ///
    /// ```
    /// # use tsundere_vm::{Engine, ProblemKind};
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let engine = Engine::new()?;
    /// let ctx = engine.context();
    /// ctx.bridge("gl").level(1);
    /// let program = tsundere_vm::compile("import { rotate } from \"host:gl\";\nrotate(1);", "app.js")?;
    /// let e = ctx.run(&program).unwrap_err();
    /// let link = e.link_error().expect("refused at its link");
    /// let p = &link.problems[0];
    /// assert_eq!((p.kind, p.bridge.as_str(), p.function.as_deref()), (ProblemKind::Missing, "gl", Some("rotate")));
    /// assert_eq!(p.message, "gl.rotate: the host has no such function");
    /// # Ok(())
    /// # }
    /// ```
    pub fn link_error(&self) -> Option<&crate::LinkError> {
        match &self.stack {
            Stack::Link(e) => Some(e),
            _ => None,
        }
    }

    /// The thrown value.
    pub fn value(&self) -> &Value<'e> {
        &self.value
    }

    /// The thrown value, to throw on or keep.
    pub fn into_value(self) -> Value<'e> {
        self.value
    }

    /// An error's `message` (`"no"` of `new Error("no")`); the ToString of any other value
    /// (`"7"` of `throw 7`).
    pub fn message(&self) -> &str {
        &self.message
    }

    /// An error's `stack` as the engine records it when the error is thrown: a line per frame
    /// the throw unwound, innermost first, `    at name (file:line:column)` (a function of a
    /// bytecode file without debug information shows its place, `#function+instruction`).
    /// `None` for a value that is not an error, or an error with no stack.
    pub fn stack(&self) -> Option<&str> {
        match &self.stack {
            Stack::Lines(s) => Some(s),
            Stack::None | Stack::Freed | Stack::Link(_) => None,
        }
    }
}

impl fmt::Display for Exception<'_> {
    /// The thrown value's ToString (`Error: no`, `7`); `{:#}` adds the stack on the lines after.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)?;
        match self.stack() {
            Some(stack) if f.alternate() => write!(f, "\n{stack}"),
            _ => Ok(()),
        }
    }
}

const _: () = assert!(size_of::<Stack>() == size_of::<Option<String>>());

impl fmt::Debug for Exception<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Exception").field("text", &self.text).field("message", &self.message).field("stack", &self.stack()).finish()
    }
}

impl<'e> From<Exception<'e>> for Value<'e> {
    /// The thrown value: `?` in a native function throws it on.
    fn from(e: Exception<'e>) -> Value<'e> {
        e.value
    }
}

/// The kind of a new error ([`Context::error`](crate::Context::error)): which of JS's error
/// constructors it is an instance of.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
#[non_exhaustive]
pub enum ErrorKind {
    /// `Error`
    Error,
    /// `TypeError`
    Type,
    /// `RangeError`
    Range,
    /// `ReferenceError`
    Reference,
    /// `SyntaxError`
    Syntax,
    /// `EvalError`
    Eval,
    /// `URIError`
    Uri,
}

impl ErrorKind {
    /// In the C API's order (`TSUN_ERROR` = 0, ...).
    pub(crate) const ALL: [ErrorKind; 7] = [ErrorKind::Error, ErrorKind::Type, ErrorKind::Range, ErrorKind::Reference, ErrorKind::Syntax, ErrorKind::Eval, ErrorKind::Uri];
}
