//! What the engine does not do, and why: the page to read before "X does not work".
//!
//! Every item was checked against this version of the engine (a program run, or the code that
//! answers it). A program that uses something missing meets one of three things:
//!
//! - **a compile error** at its place: [`Error::Compile`](crate::Error::Compile) from
//!   [`compile`](crate::compile) or [`Context::eval`](crate::Context::eval), nothing run;
//! - **something absent or different**: `typeof Intl` is `"undefined"`, `toLocaleString` gives
//!   `toString`'s text;
//! - for a few forms the engine cannot represent yet, **the end of the process**: `tsun: error:
//!   <what> is not supported yet` on stderr and exit status 1, from inside the host's call. Not
//!   an exception, so that no program goes on with a behaviour JS does not have; a host cannot
//!   catch it. They are marked *(ends the process)* below, and gathered in "Forms that end the
//!   process".
//!
//! # Left out of the language on purpose
//!
//! - **Modules**: `import`, `export`, `import()`, `import.meta` and top-level `await` are compile
//!   errors (`import / export is not supported yet`). A program is one script; linking is a
//!   bundler's job (it also shakes the tree, which an engine cannot). *Instead*: bundle to one
//!   script (esbuild `--bundle --format=iife`, Rollup's `iife`), or hand a bundler's SWC tree
//!   over with the `bundler` feature; wrap top-level `await` in an async function.
//! - **Code from text at run time**: `eval(text)`, `Function(text)` and `new Function(...)` throw
//!   (`eval(): running code from source text at run time is not supported`). The engine runs
//!   what a compiler made ahead, and a build without the `compiler` feature has no compiler.
//!   *Instead*: the host compiles text with [`Context::eval`](crate::Context::eval), which a
//!   native function can offer to JS (its documentation has the example).
//! - **Sloppy mode**: every program is strict. `with`, legacy octal literals and duplicate
//!   parameter names are compile errors; `this` of a plain call is `undefined`; `f.caller` is
//!   `undefined`. An assignment to a name the
//!   program does not declare is a compile error (`` `x` is not defined ``) even when the host or
//!   another program put `x` on the global object: write `globalThis.x = v`. (A *read* of an
//!   undeclared name looks the global object up when it runs, so host functions on it are found.)
//! - **`Intl`** is absent, and with it locale data: `toLocaleString` gives `toString`'s text,
//!   `toLocaleUpperCase` is `toUpperCase`, `localeCompare` compares UTF-16 code units, `Date`'s
//!   locale methods give its plain texts. *Instead*: format in the host (a native function) or
//!   with a JS library.
//! - **Shared memory**: `SharedArrayBuffer` and `Atomics` are absent. One thread runs JS and
//!   there are no workers. *Instead*: threads are the host's; bytes cross through buffers lent to
//!   native functions ([`Value::with_bytes`](crate::Value::with_bytes), `&mut [u8]` parameters).
//! - **Not in the language yet, or not in the engine's contract**: Temporal, `ShadowRealm`,
//!   decorators (a compile error), `using` declarations (a parse error), `Float16Array`,
//!   `Array.fromAsync`, resizable buffers and `ArrayBuffer.prototype.transfer` (so no buffer is
//!   ever detached), `structuredClone`, `RegExp.escape`, the legacy `RegExp.$1` & co.,
//!   `FinalizationRegistry` (`WeakRef` is there), `__defineGetter__` & co. *Instead*: have
//!   TypeScript or the bundler lower decorators and `using`; the rest the host provides if it needs
//!   it. These are the features the conformance run leaves out (the repository's
//!   `tests/test262.ts`, `OUT_OF_SCOPE`).
//! - **`Object.prototype.__proto__`**: reading or assigning an inherited `__proto__`, or `"__proto__"
//!   in o` *(ends the process)*. An accessor there would keep every property add from being
//!   cached. `{ __proto__: p }` in a literal sets the prototype as in JS. *Instead*:
//!   `Object.getPrototypeOf` / `Object.setPrototypeOf`.
//! - **`debugger`** is a compile error. *Instead*: strip it (bundlers can).
//! - **A function's source text**: `String(f)` is `function () { [native code] }`: the engine
//!   keeps bytecode, not text.
//! - **What a browser or Node adds to JS** is not the engine's: `setTimeout`, `setInterval`,
//!   `queueMicrotask`, `TextEncoder`, `TextDecoder`, `fetch`, `URL`, `atob`, `require`, `process`
//!   are all `undefined`. `console` has `log`, `error`, `warn`, `info` and `debug`, and prints to
//!   the process's stdout and stderr. Promise reactions run when the host says
//!   ([`Context::run_jobs`](crate::Context::run_jobs)). *Instead*: the host defines what its
//!   programs need as native functions ([`Context::function`](crate::Context::function)); a timer
//!   is the host's loop calling a [`Callback`](crate::Callback).
//! - **`console` and objects**: an object prints as its ToString (`[object Object]`, an array's
//!   join), not as Node's inspector shows it; `%o`, `%O` and `%j` *(end the process)*. *Instead*:
//!   `JSON.stringify`.
//! - **`Date`**: local time is UTC (no host supplies a time zone yet), and `Date.parse` takes the
//!   ISO format and what `toString` / `toUTCString` write, NaN for anything else.
//! - **`Math.random`** starts from a fixed seed: every run draws the same sequence (a reproducible
//!   run). *Instead*: replace it with the host's generator (`Math.random` is writable, from JS or
//!   from Rust).
//! - **Recursion through native frames**: a plain call uses no native stack and recurses deep
//!   (100,000 levels run; past the engine's register stack a RangeError), but a recursion that
//!   passes through an accessor, a `toString` / `valueOf`
//!   conversion, `call` / `apply` / `bind` or a builtin's callback (`map`) throws JS's RangeError
//!   after about 350 levels with the default native stack budget of 256 KB. *Instead*:
//!   [`Engine::set_stack_budget`](crate::Engine::set_stack_budget), on a thread whose stack has
//!   room.
//!
//! # Not there yet
//!
//! Inside what the engine means to cover (test262 passes 94.2 % of that scope), what still fails:
//!
//! - **Arrays**: an accessor as an element, an element that is not writable, enumerable and
//!   configurable, a `length` made read-only on its own, an array as a `WeakMap` key or `WeakSet`
//!   value *(each ends the process)*. Freezing, sealing and `preventExtensions` of a whole array
//!   work; holes work. `Array.prototype` is a plain object (`Array.isArray(Array.prototype)` is
//!   false).
//! - **The temporal dead zone across functions**: a function that runs before the declaration of
//!   a module-level `let` / `const` it reads gets `undefined`, not a ReferenceError (a read in the
//!   binding's own function throws).
//! - **The global object as `this`**: `this` at a script's top level is `undefined`, where JS
//!   gives the global object. *Instead*: `globalThis`.
//! - **A `String` wrapper** (`new String("ab")`) has no index properties: `[0]` is `undefined`.
//! - Some Proxy invariants, a part of the early errors, `Number.parseInt !== parseInt`; an error
//!   message names the value where V8 names the expression (`5 is not a function`), and assigning
//!   a `const` is a compile error rather than a TypeError when it runs.
//!
//! The repository's regression cases marked `@skip` are these, one each, with node's answer.
//!
//! # Forms that end the process
//!
//! Each prints `tsun: error: <what> is not supported yet` and exits with status 1: the
//! inherited `__proto__` accessor; an accessor as an array element, an element's attributes other
//! than the defaults, a read-only `length` of its own or a `length` defined; an array as a
//! `WeakMap` key; `console.log`'s `%o`, `%O`, `%j`; a function that captures more than 255
//! variables; more than 16 million holes added to an array at once, an array of 2^31 - 2^16
//! elements or more, more than 2^31 symbols. The engine also ends the process when memory runs out
//! (`tsun: error: out of memory`). *What to do*: a host that runs programs nobody vetted runs them
//! in a child process.
//!
//! # Limits of the embedding
//!
//! - **One engine per process.** The engine's runtime state is the process's. A second
//!   [`Engine::new`](crate::Engine::new) fails with [`Error::EngineExists`](crate::Error::EngineExists);
//!   tests and libraries share one with [`Engine::shared`](crate::Engine::shared). Isolation is
//!   per [`Context`](crate::Context): each has its own globals and builtins, over one heap.
//! - **One thread at a time.** Values, contexts and the engine are `!Send`; the engine moves to
//!   another thread whole ([`Engine::adopt_thread`](crate::Engine::adopt_thread),
//!   [`Handover`](crate::Handover)), or turn by turn with the shared engine. Compiling or loading a
//!   file on a thread that does not run the engine waits for it.
//! - **No memory or time limit** per context or per engine: a loop that never ends runs until the
//!   process is stopped, and the engine collects cycles but never refuses memory (it ends the
//!   process when the system does). *Instead*: programs nobody vetted run in a child process with
//!   the operating system's limits (the repository's `tsun-dev`, built with its `mem-limit`
//!   feature, ends past `TSUN_MAX_MB` through a global allocator: the way a host does it too).
//!   The only budget is the native stack's ([`Engine::set_stack_budget`](crate::Engine::set_stack_budget)).
//! - **A bytecode file belongs to its engine**: an engine of another minor version, or another
//!   opcode table, refuses it ([`Program::from_bytes`](crate::Program::from_bytes)); compile with
//!   the version that runs it.
//! - **Platforms**: built and tested on 64-bit x86 (Windows, Linux) and 64-bit ARM (Android;
//!   macOS, including the JIT). The JIT (`dere`) needs memory it may make executable: an Android
//!   app's process may be denied it, and then every function stays interpreted (the same results,
//!   slower); iOS never has it.
//! - **What the API does not have yet**: the crate's front page, "Left out" (integration with
//!   Rust's `async`, weak references to JS objects, symbols made from Rust, a host class JS can
//!   `new`, a derive of [`Struct`](crate::Struct), ...).
