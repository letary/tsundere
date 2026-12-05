//! A context's bridges: the host's functions a program imports by name ([`Bridge`],
//! [`Context::bridge`]), and what a program imports ([`Imports`]).

use crate::{Context, Error, FunctionOptions, TypedFn, Value};

/// What a program imports from its host (`import { f } from "host:gl"`): the bridges it needs,
/// each with the least level it needs, and each function with its bridge, its name, the signature
/// the program declared for it and whether it is optional. Read from a bytecode file with no
/// engine ([`file::imports`](crate::file::imports)) or of a [`Program`](crate::Program)
/// ([`Program::imports`](crate::Program::imports)): a host that sees a program needs no bridge
/// `gl` need not start its 3D engine.
pub use tsundere_core::imports::{Bridge as BridgeNeed, Import, ImportSig, Imports};

/// Why a program does not link to its host ([`Error::Link`], [`Exception::link_error`](crate::Exception::link_error)):
/// `problems`, each a [`LinkProblem`] (its [`ProblemKind`], its bridge, its function, its line),
/// and as text, `the program does not link to its host:` and the lines.
pub use tsundere_core::imports::{LinkError, LinkProblem, ProblemKind};

/// A bridge of the host's in one context: the functions a program imports from `host:<name>`
/// (`import { setPosition } from "host:gl"`), and its level. A program's imports are linked when
/// it is loaded ([`Context::run`], [`Context::eval`]): each one put into its module slot, so a call
/// of it looks nothing up, and its declared signature checked against the function's own. A
/// required import the bridge lacks, a signature that does not match, a level below the one the
/// program needs: the program does not run, and the error lists every problem
/// ([`Context::link`] tells beforehand). Made by [`Context::bridge`].
///
/// ```
/// # use tsundere_vm::Engine;
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// let engine = Engine::new()?;
/// let ctx = engine.context();
/// let gl = ctx.bridge("gl").level(4);
/// gl.function("scale", |x: f64, k: f32| x * k as f64);
/// // A function of the bridge is a function: the host may put it on an object too.
/// let len = gl.function("len", |x: f64, y: f64| x.hypot(y));
/// ctx.global().set(&ctx, "len", len)?;
/// let source = "declare module \"host:gl\" {\n  type Level = 3;\n  function scale(x: f64, k: f32): f64;\n}\n\
///               import { scale } from \"host:gl\";\nglobalThis.r = scale(2, 1.5) + len(3, 4);";
/// ctx.eval(source, "app.ts")?;
/// assert_eq!(ctx.global().get(&ctx, "r")?.as_number(), Some(8.0));
/// // What the program does not find is no surprise at a call: it does not run.
/// let e = ctx.eval("import { rotate } from \"host:gl\";\nrotate(1);", "bad.js").unwrap_err();
/// assert!(e.to_string().contains("gl.rotate: the host has no such function"));
/// # Ok(())
/// # }
/// ```
pub struct Bridge<'c, 'e> {
    ctx: &'c Context<'e>,
    name: String,
}

impl<'e> Context<'e> {
    /// The host's bridge `name` in this context, made at level 0 when it has none yet: what a
    /// program imports from `host:<name>`. A context's bridges are its own, and go with it.
    ///
    /// # Panics
    ///
    /// When `name` is empty or longer than 255 bytes.
    pub fn bridge(&self, name: &str) -> Bridge<'_, 'e> {
        self.inner.check(false);
        let vm = self.inner.vm();
        // SAFETY: the VM lives as long as the engine; a table of the host's, no JS runs.
        unsafe {
            let level = (*vm).bridge_level_of(self.id, name).unwrap_or(0);
            (*vm).bridge_level(self.id, name, level).unwrap_or_else(|e| panic!("the bridge {name:?}: {e}"));
        }
        Bridge { ctx: self, name: name.to_string() }
    }

    /// Whether `program` links to this context's bridges as they are now: `Err` lists every
    /// problem ([`Error::Link`]), as running it would fail with them. Nothing runs.
    pub fn link(&self, program: &crate::Program) -> Result<(), Error<'e>> {
        let imports = program.imports();
        if imports.functions.is_empty() && imports.bridges.is_empty() {
            return Ok(());
        }
        self.inner.check(false);
        // SAFETY: the VM lives as long as the engine; the link only reads the bridges.
        unsafe { crate::shared::link_check(self.inner.vm(), self.id, &imports) }.map_err(Error::Link)
    }
}

impl<'c, 'e> Bridge<'c, 'e> {
    /// The bridge's name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Sets the bridge's level: a program that needs a higher one does not link.
    pub fn level(self, level: u32) -> Bridge<'c, 'e> {
        self.set_level(level);
        self
    }

    /// Sets the bridge's level (`level`, by reference).
    pub fn set_level(&self, level: u32) {
        self.ctx.inner.check(false);
        // SAFETY: the VM lives as long as the engine; the name was checked when the bridge was made.
        let _ = unsafe { (*self.ctx.inner.vm()).bridge_level(self.ctx.id, &self.name, level) };
    }

    /// The bridge's level.
    pub fn get_level(&self) -> u32 {
        // SAFETY: the VM lives as long as the engine.
        unsafe { (*self.ctx.inner.vm()).bridge_level_of(self.ctx.id, &self.name) }.unwrap_or(0)
    }

    /// A typed function named `name` ([`Context::function`]) in the bridge, in place of what had
    /// that name; also returned, for the host to keep or to put on an object as well.
    ///
    /// # Panics
    ///
    /// When `name` is empty or longer than 255 bytes.
    pub fn function<M, F: TypedFn<M>>(&self, name: &str, f: F) -> Value<'e> {
        self.function_with(name, FunctionOptions::new(), f)
    }

    /// [`function`](Bridge::function) with options ([`Context::function_with`]).
    pub fn function_with<M, F: TypedFn<M>>(&self, name: &str, options: FunctionOptions, f: F) -> Value<'e> {
        let v = self.ctx.function_with(name, options, f);
        self.insert(name, &v).unwrap_or_else(|e| panic!("{}.{name}: {e}", self.name));
        v
    }

    /// An untyped function ([`Context::function_untyped`]) in the bridge, as
    /// [`function`](Bridge::function) puts one. It links to whatever signature a program declares
    /// for it (it has none to match): it gets its arguments as the program's call passes them and
    /// converts them itself, and a typed call holds its result to the declared type at run time
    /// (a string where an `f64` is declared is a TypeError). What lets a host give its functions
    /// signatures one at a time, with no program to rebuild.
    pub fn function_untyped<F>(&self, name: &str, length: u8, f: F) -> Value<'e>
    where
        F: for<'a> Fn(&Context<'a>, &Value<'a>, &[Value<'a>]) -> Result<Value<'a>, Value<'a>> + 'static,
    {
        let v = self.ctx.function_untyped(name, length, f);
        self.insert(name, &v).unwrap_or_else(|e| panic!("{}.{name}: {e}", self.name));
        v
    }

    /// Puts a native function the host made (with [`Context::function`] or another way, the C
    /// API's included) into the bridge as `name`, in place of what had that name. A program loaded
    /// before keeps what it linked. `Err` for a value that is no native function (a JS function, a
    /// bound function), or a name that is empty or longer than 255 bytes.
    pub fn insert(&self, name: &str, f: &Value<'e>) -> Result<(), Error<'e>> {
        self.ctx.inner.check(false);
        // SAFETY: the VM lives as long as the engine; the value is alive (borrowed), and the
        // bridge takes a count of its own.
        unsafe { crate::shared::bridge_set(self.ctx.inner.vm(), self.ctx.id, &self.name, name, f.handle()) }.map_err(|e| {
            let problem = LinkProblem { kind: ProblemKind::Refused, bridge: self.name.clone(), function: Some(name.to_string()), message: format!("{}.{name}: {e}", self.name) };
            Error::Link(LinkError { problems: vec![problem] })
        })
    }

    /// The function the bridge has as `name`.
    pub fn get(&self, name: &str) -> Option<Value<'e>> {
        // SAFETY: the VM lives as long as the engine; the bridge's value, a count taken for ours.
        unsafe { crate::shared::bridge_get(self.ctx.inner.vm(), self.ctx.id, &self.name, name) }.map(Value::new)
    }
}
