//! [`info`]: what this build of the engine is, for a host to log when it starts or to show in an
//! "about" screen. Nothing here needs an engine or runs JS.

use core::fmt;

/// What this build of the engine is: its version, the bytecode files it reads, how it runs code.
/// [`info`] gives it; its `Display` is the one line a host logs, worded the same in every host:
///
/// ```text
/// tsundere 0.5.2 (bytecode 16, opcodes 3fa91c07), optimized, tail dispatch, JIT on, compiler on
/// ```
///
/// More may be added in a release: read the fields by name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Info {
    /// The engine's version (its crates' one version, `0.5.2`).
    pub version: &'static str,
    /// The bytecode format this engine reads and writes ([`file::VERSION`](crate::file::VERSION)).
    pub bytecode: u32,
    /// The fingerprint of the opcode table: a bytecode file loads only when its format and this
    /// both match, so two builds of one version from unreleased commits can still differ here.
    pub opcodes: u32,
    /// The interpreter was compiled optimised: `false` in a debug build, several times slower.
    pub optimized: bool,
    /// How the interpreter goes from one instruction to the next.
    pub dispatch: Dispatch,
    /// Whether typed functions are compiled to machine code.
    pub jit: Jit,
    /// The engine compiles script text ([`compile`](crate::compile), `Context::eval`): without the
    /// `compiler` feature it runs bytecode files only.
    pub compiler: bool,
    /// The features of a build for measuring or testing, never for shipping (`profile`, `stats`,
    /// `no-ic`…): empty in a build to ship.
    pub diagnostics: &'static [&'static str],
}

/// How the interpreter goes from one instruction to the next (docs/interpreter.md, "Dispatch").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Dispatch {
    /// Guaranteed tail calls between the instructions' handlers (x86-64 and AArch64).
    Tail,
    /// One loop over a `match` (other targets, or the `loop-dispatch` feature).
    Loop,
}

/// The JIT (the `dere` feature: Cranelift, machine code for typed functions).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Jit {
    /// Built in and switched on. It starts at its first compile: until then this says nothing of
    /// whether it can (`Unavailable` once it could not).
    On,
    /// Not built in (no `dere` feature).
    NotBuilt,
    /// Built in, switched off by the environment (`TSUN_DERE=0`).
    Off,
    /// Built in and switched on, but it could not start, and everything runs interpreted: why (no
    /// executable memory, as under a hardened runtime without the JIT's entitlement).
    Unavailable(&'static str),
}

/// What this build of the engine is (see [`Info`]). Cheap: a host may call it whenever it shows
/// it. The JIT's state is the process's at the call ([`Jit::On`] until a failed start says
/// otherwise).
///
/// ```
/// let info = tsundere_vm::info();
/// assert_eq!(info.bytecode, tsundere_vm::file::VERSION);
/// assert!(info.to_string().starts_with(&format!("tsundere {} (bytecode ", info.version)));
/// ```
pub fn info() -> Info {
    Info {
        version: env!("CARGO_PKG_VERSION"),
        bytecode: tsundere_core::bytecode::VERSION,
        opcodes: tsundere_core::bytecode::opcodes(),
        optimized: tsundere_core::made::OPT_LEVEL != "0",
        dispatch: if tsundere_core::made::TAIL_DISPATCH { Dispatch::Tail } else { Dispatch::Loop },
        jit: jit(),
        compiler: cfg!(feature = "compiler"),
        diagnostics: tsundere_core::made::diagnostics(),
    }
}

#[cfg(feature = "dere")]
fn jit() -> Jit {
    if !crate::shared::jit_switched_on() {
        Jit::Off
    } else if let Some(why) = tsundere_jit::unavailable() {
        Jit::Unavailable(why)
    } else {
        Jit::On
    }
}

#[cfg(not(feature = "dere"))]
fn jit() -> Jit {
    Jit::NotBuilt
}

impl fmt::Display for Info {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "tsundere {} (bytecode {}, opcodes {:08x}), ", self.version, self.bytecode, self.opcodes)?;
        f.write_str(if self.optimized { "optimized" } else { "unoptimized (a debug build)" })?;
        f.write_str(match self.dispatch {
            Dispatch::Tail => ", tail dispatch",
            Dispatch::Loop => ", loop dispatch",
        })?;
        match self.jit {
            Jit::On => f.write_str(", JIT on")?,
            Jit::NotBuilt => f.write_str(", JIT off (not built in)")?,
            Jit::Off => f.write_str(", JIT off (TSUN_DERE=0)")?,
            Jit::Unavailable(why) => write!(f, ", JIT unavailable ({why})")?,
        }
        f.write_str(if self.compiler { ", compiler on" } else { ", bytecode only" })?;
        if !self.diagnostics.is_empty() {
            write!(f, ", diagnostic build: {}", self.diagnostics.join(", "))?;
        }
        Ok(())
    }
}
