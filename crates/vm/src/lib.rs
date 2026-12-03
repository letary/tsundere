//! tsundere: a TypeScript interpreter in Rust. This crate is the engine's library, the one a
//! program depends on: TypeScript or JavaScript text compiled to a bytecode file, the file read,
//! checked and run, and (feature `bundler`) the entry a bundler hands its tree to. The crates
//! behind it (`tsundere-core`, `tsundere-compiler`, `tsundere-builtins`, `tsundere-regexp`,
//! `tsundere-jit`) are published only because this one needs them; they promise nothing, and what
//! is here is the promise.
//!
//! The engine builds on a pinned nightly Rust (the repository's `rust-toolchain.toml`): it uses
//! features stable Rust does not have yet, guaranteed tail calls for the interpreter's dispatch
//! among them.
//!
//! # Compile and run
//!
//! A program is one script: a bundler has linked its modules. [`compile`] makes its bytecode file;
//! [`run`] runs a file or, with the compiler, the text itself.
//!
//! ```
//! # fn main() -> Result<(), tsundere_vm::Error> {
//! let code = "function area(w: f64, h: f64): f64 {\n  return w * h;\n}\nprint(area(3, 1.5));\n";
//! let file = tsundere_vm::compile(code, "app.ts")?;
//! assert!(tsundere_vm::file::is_bytecode(&file));
//! tsundere_vm::run(&file, "app.ts")?; // prints 4.5
//!
//! // An exception nothing catches ends the run.
//! let err = tsundere_vm::run(b"throw new Error('no')", "app.js").unwrap_err();
//! assert_eq!(err.to_string(), "Uncaught Error: no");
//! # Ok(())
//! # }
//! ```
//!
//! The file is verified when it is loaded: nothing in it is trusted, and an engine of another
//! version refuses it ([`file::VERSION`]). Its first lines can carry text a host reads without
//! running anything ([`file::preamble`]).
//!
//! ```
//! # fn main() -> Result<(), tsundere_vm::Error> {
//! let file = tsundere_vm::compile("// name: demo\n\nprint(1);\n", "app.js")?;
//! assert_eq!(tsundere_vm::file::preamble(&file), Some("// name: demo\n\n"));
//! let stamped = tsundere_vm::file::with_preamble(&file, "// name: demo\n// built: today\n\n").unwrap();
//! tsundere_vm::file::verify(&stamped)?;
//! assert!(tsundere_vm::file::disassemble(&stamped)?.len() > 0);
//! # Ok(())
//! # }
//! ```
//!
//! # Declared types
//!
//! A program may declare `f64` and `i32` (aliases of `number` to TypeScript): a variable, a
//! parameter or a result declared so holds a double or an int32 and nothing else, proven when it
//! is compiled, and the interpreter runs its arithmetic on unboxed numbers. A class that
//! `implements Struct` with `f64` / `i32` fields keeps one layout for life; `f64[]` / `i32[]` are
//! dense arrays of numbers. Everything else is ordinary JavaScript. The rules are in the
//! repository's ARCHITECTURE.md ("Types").
//!
//! # Features
//!
//! - `compiler` (default): [`compile`], and [`run`] of text. Without it the library loads and
//!   runs bytecode files only, and links no parser (no SWC): what a device links when its
//!   programs are compiled elsewhere.
//! - `bundler`: the `bundler` module, the entry for a bundler that hands over its syntax tree
//!   (SWC's) with the declared types it collected. Implies `compiler`.
//! - `dere`: [`run`] compiles the functions with typed code to machine code with Cranelift (the
//!   engine's JIT, the half of it that warms to the code it likes); `TSUN_DERE=0` in the
//!   environment leaves it off.

#![cfg_attr(docsrs, feature(doc_cfg))]

/// The compiler interns names in state of the process: one compile at a time.
#[cfg(feature = "compiler")]
static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Why a program did not compile, load or run to its end. `to_string` is the message a person
/// reads.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// The source does not compile: `<file>:<line>:<column>: <what>`.
    Compile(String),
    /// The bytes are not a program this engine runs: a bytecode file the reader or the verifier
    /// refuses (another version of the engine, a malformed or unsound file, a global this engine
    /// does not have), or text without the `compiler` feature.
    Load(String),
    /// The program threw a value that nothing caught: the value as a string (ToString).
    Uncaught(String),
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Error::Compile(m) | Error::Load(m) => f.write_str(m),
            Error::Uncaught(v) => write!(f, "Uncaught {v}"),
        }
    }
}

impl std::error::Error for Error {}

/// The bytecode file of a program: what `tsun-dev compile` writes, and what an engine of this
/// version loads in place of the text ([`run`], the C API's `tsun_eval`), verifying it first.
///
/// `code` is one script, TypeScript or JavaScript: a bundler has linked the program. `name` is
/// the file the bytecode file records as its source, which an error's `stack` reads
/// (`<name>:<line>:<column>`); a name that ends in `.ts` is parsed as TypeScript, any other as
/// JavaScript.
///
/// The line comments `code` starts with (a bundler's header) are the file's preamble, kept as text
/// ([`file::preamble`]); positions count their lines, so they are the lines of `code`.
///
/// The file belongs to this version of the engine: it carries the format's version and a
/// fingerprint of the opcode table, and an engine with another refuses it.
#[cfg(feature = "compiler")]
#[cfg_attr(docsrs, doc(cfg(feature = "compiler")))]
pub fn compile(code: &str, name: &str) -> Result<Vec<u8>, Error> {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let globals = tsundere_builtins::REALM.global_names();
    tsundere_compiler::bytecode(code, name, &globals).map_err(Error::Compile)
}

/// Runs a program to its end: its top-level code, then the jobs it left (promise reactions) until
/// none is. `code` is a bytecode file, loaded and verified, or (with the `compiler` feature) a
/// script's text, compiled; `name` names a script as [`compile`]'s does. Each call runs in a VM of
/// its own with the engine's builtins (`print`, `console`, `Math`, ...), dropped at the end.
///
/// **Provisional.** This is what `tsun-dev run` does, and all a Rust program can do with the
/// engine today: no globals of the caller's, no native functions, no calls into the program,
/// nothing back but how it ended. The embedding API that will do those (a realm, values, calls)
/// is not designed yet; this function may change or go when it is.
pub fn run(code: &[u8], name: &str) -> Result<(), Error> {
    let module = load(code, name)?;
    #[cfg(feature = "dere")]
    jit();
    let mut vm = tsundere_core::Vm::new(&tsundere_builtins::REALM);
    vm.run_module(module).and_then(|()| vm.run_jobs()).map_err(Error::Uncaught)
}

/// The module of a bytecode file or a script.
fn load(code: &[u8], name: &str) -> Result<tsundere_core::Module, Error> {
    let globals = tsundere_builtins::REALM.global_names();
    if file::is_bytecode(code) {
        return tsundere_core::bytecode::read(code, &globals).map_err(|e| Error::Load(e.to_string()));
    }
    #[cfg(feature = "compiler")]
    {
        let src = core::str::from_utf8(code).map_err(|_| Error::Load(format!("{name}: neither a bytecode file nor UTF-8 text")))?;
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        tsundere_compiler::compile(src, name, &globals).map_err(Error::Compile)
    }
    #[cfg(not(feature = "compiler"))]
    Err(Error::Load(format!("{name}: not a bytecode file, and this build has no compiler (the `compiler` feature)")))
}

/// Installs the JIT, once, unless `TSUN_DERE=0`.
#[cfg(feature = "dere")]
fn jit() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if std::env::var("TSUN_DERE").as_deref() != Ok("0") {
            // SAFETY: written once, before the first VM this library makes runs; a VM only reads
            // it, when it decides to compile a function.
            unsafe { tsundere_core::vm::JIT_COMPILE = Some(tsundere_jit::compile) };
        }
    });
}

/// The bytecode file: what is in one, read without running it.
///
/// The layout belongs to one version of the engine (`tsundere-core`'s `bytecode.rs` describes it).
/// What every version keeps in place is the start: the magic `\0tsu`, the format's
/// [`VERSION`](file::VERSION), the opcode table's fingerprint, then the preamble.
pub mod file {
    use super::Error;

    /// The format's version: it changes with the layout, or when an opcode keeps its name and form
    /// but not its meaning. A file of another version, or of another opcode table, is refused.
    pub const VERSION: u32 = tsundere_core::bytecode::VERSION;

    /// Whether `bytes` start as a bytecode file does (`\0tsu`: no source text starts with that
    /// byte), of any version.
    pub fn is_bytecode(bytes: &[u8]) -> bool {
        tsundere_core::bytecode::is_bytecode(bytes)
    }

    /// Whether `bytes` are a bytecode file of this engine's version (its format and its opcode
    /// table), which loading then checks in full: what a host asks before it commits to a file it
    /// could still replace by the script.
    pub fn fits(bytes: &[u8]) -> bool {
        tsundere_core::bytecode::fits(bytes)
    }

    /// The preamble of a bytecode file of any version: the line comments its script started with
    /// (a bundle's header), as text. `None` when the bytes are not a bytecode file, or the
    /// preamble is not UTF-8.
    pub fn preamble(bytes: &[u8]) -> Option<&str> {
        core::str::from_utf8(tsundere_core::bytecode::preamble(bytes)?).ok()
    }

    /// The file with `text` in place of its preamble, nothing compiled again: a tool that changes
    /// a bundle's header changes its bytecode file's the same way. `text` is whole lines of `//`
    /// comments (and the empty lines after them), as a script would start with; the file's
    /// positions count its lines. `None` when the bytes are not a bytecode file.
    pub fn with_preamble(bytes: &[u8], text: &str) -> Option<Vec<u8>> {
        tsundere_core::bytecode::with_preamble(bytes, text)
    }

    /// Loads the file as [`run`](super::run) does, which runs the bytecode verifier over it, and
    /// runs nothing: `Ok` when this engine would run it.
    pub fn verify(bytes: &[u8]) -> Result<(), Error> {
        read(bytes).map(drop)
    }

    /// The file's functions and their instructions as text (what `tsun-dev dis` prints), once it
    /// is loaded and verified. The listing is for a person and changes with the engine.
    pub fn disassemble(bytes: &[u8]) -> Result<String, Error> {
        read(bytes).map(|m| tsundere_core::dis::module(&m))
    }

    fn read(bytes: &[u8]) -> Result<tsundere_core::Module, Error> {
        tsundere_core::bytecode::read(bytes, &tsundere_builtins::REALM.global_names()).map_err(|e| Error::Load(e.to_string()))
    }
}

/// The entry for a bundler: its syntax tree compiled in place of the text it prints, with the
/// declared types it collected from the modules before it stripped them.
///
/// A bundler parses the modules, links them and minifies the result; the text it prints has lost
/// what the engine wants of the sources: where each statement came from (file, line, column), the
/// functions' names before the minifier renamed them, and the declared types, which TypeScript's
/// syntax carried. Handing the tree over keeps all three: an error's `stack` reads
/// `at Player.update (/src/player.ts:42:7)` with no source map, and the bundle's typed code is
/// compiled typed.
///
/// The tree is SWC's, of the versions re-exported here (`swc_common` 28, `swc_ecma_ast` 31): a
/// bundler built on SWC hands its own tree over only when it resolves the same versions. A
/// change of them is a new minor version of this crate.
///
/// [`check`](bundler::check) is the other half: the modules as written, before linking, held to
/// the rules of the declared types, so that an error of the program's types fails the build at its
/// place.
///
/// ```no_run
/// use tsundere_vm::bundler::{self, Options, RealNames, TypeTable, swc_common, swc_ecma_ast};
///
/// /// A bundle's bytecode file: the linked tree, its source map, the real names, the table.
/// fn file_of(
///     module: &swc_ecma_ast::Module,
///     cm: &swc_common::sync::Lrc<swc_common::SourceMap>,
///     names: &RealNames,
///     types: &TypeTable,
/// ) -> Result<Vec<u8>, tsundere_vm::Error> {
///     let (file, report) = bundler::bytecode_tree(module, cm, names, types, &Options::default())?;
///     for (_, why) in &report.dropped {
///         eprintln!("a declared type left out: {why}");
///     }
///     Ok(file)
/// }
/// ```
#[cfg(feature = "bundler")]
#[cfg_attr(docsrs, doc(cfg(feature = "bundler")))]
pub mod bundler {
    use std::collections::HashMap;

    use super::{Error, ONE};

    pub use swc_common;
    pub use swc_ecma_ast;
    #[doc(inline)]
    pub use tsundere_compiler::{Hint, NumType, RealNames, Signature, TableReport, TypeTable, TypedArray};

    /// How [`bytecode_tree`] writes a file.
    #[derive(Clone, Copy, Debug)]
    pub struct Options {
        /// With the debug section: each function's positions in the program's source files and
        /// its real name, which an error's `stack` reads. Without it the file is smaller, and a
        /// stack names a function by its place in the file, `#<function>+<instruction>`, which the
        /// section the file was cut from decodes.
        pub debug: bool,
    }

    impl Default for Options {
        fn default() -> Options {
            Options { debug: true }
        }
    }

    /// The bytecode file of a program a bundler has as a tree: `module` is the linked (and
    /// minified) program, the one script it would print, and `cm` the source map its spans belong
    /// to. The positions in the file are those of the source files the statements came from (file,
    /// line, column). `names` give the real names a stack shows ([`RealNames`]); a function not in
    /// it is shown by the name it has in the tree, which stays its `name` property either way. The
    /// module's top level is compiled as a script's.
    ///
    /// `types` are the declared types the bundler collected ([`TypeTable`]). The file's typed code
    /// is compiled with those the tree still bears out: what the minifier did can make a type no
    /// longer hold (a function inlined into an expression, variables merged), and such an entry is
    /// left out, never an error. The [`TableReport`] says what became of them.
    ///
    /// The file has an empty preamble ([`file::with_preamble`](crate::file::with_preamble) gives it
    /// one; the positions do not move). Running it gives the results of running the text the
    /// bundler prints for the same tree, which [`compile`](crate::compile) compiles (typed or not);
    /// the two files may differ.
    pub fn bytecode_tree(
        module: &swc_ecma_ast::Module,
        cm: &swc_common::sync::Lrc<swc_common::SourceMap>,
        names: &RealNames,
        types: &TypeTable,
        options: &Options,
    ) -> Result<(Vec<u8>, TableReport), Error> {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let globals = tsundere_builtins::REALM.global_names();
        tsundere_compiler::bytecode_tree(module, cm, &globals, names, types, options.debug).map_err(Error::Compile)
    }

    /// The errors of the declared types in one of a program's modules, as a bundler parsed it
    /// (TypeScript's syntax stripped, before linking): each `<file>:<line>:<column>: <what>` at its
    /// place in the source. `types` hold the module's declared types as [`bytecode_tree`]'s do, but
    /// strictly: by the rules the engine compiles typed code by, an error of them is the program's.
    /// `imports` are the typed functions the module imports, by their local names. A module the
    /// compiler cannot compile for another reason is checked up to that point.
    pub fn check(
        module: &swc_ecma_ast::Module,
        cm: &swc_common::sync::Lrc<swc_common::SourceMap>,
        types: &TypeTable,
        imports: &HashMap<String, Signature>,
    ) -> Vec<String> {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let globals = tsundere_builtins::REALM.global_names();
        tsundere_compiler::check(module, cm, &globals, types, imports)
    }
}
