//! What the engine does not do, and why: the page to read before "X does not work".
//!
//! Every item was checked against this version of the engine (a program run, or the code that
//! answers it). A program that uses something missing meets one of three things:
//!
//! - **a compile error** at its place: [`Error::Compile`](crate::Error::Compile) from
//!   [`compile`](crate::compile) or [`Context::eval`](crate::Context::eval), nothing run;
//! - **something absent or different**: `typeof Intl` is `"undefined"`, `toLocaleString` gives
//!   `toString`'s text;
//! - for a few forms the engine cannot represent yet, **an error that says so**, thrown where the
//!   program asks for it: a TypeError (a RangeError for a size past the engine's limits) whose
//!   message is `<what> is not supported by this engine`. The program goes on only if it catches
//!   it, a visible difference rather than a behaviour JS does not have; uncaught, it is the
//!   host's [`Error::Thrown`](crate::Error::Thrown) like any other. They are marked *(throws)*
//!   below, and gathered in "Forms that throw".
//!
//! Nothing a program does ends the process or panics. What can is the engine's own business:
//! "Memory" and "Internal errors" below.
//!
//! # Left out of the language on purpose
//!
//! - **Modules**: `import`, `export`, `import()`, `import.meta` and top-level `await` are compile
//!   errors (`import / export is not supported yet`), but for the named imports of a host's
//!   functions (`import { f } from "host:gl"`, [`Bridge`](crate::Bridge)). A program is one
//!   script; linking is a bundler's job (it also shakes the tree, which an engine cannot).
//!   *Instead*: bundle to one script (esbuild `--bundle --format=iife`, Rollup's `iife`), or hand a
//!   bundler's SWC tree over with the `bundler` feature; wrap top-level `await` in an async
//!   function.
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
//! - **`Object.prototype.__proto__`** reads and sets the prototype as in JS (`"__proto__" in o`
//!   too), but it is no property of `Object.prototype`'s own: no descriptor
//!   (`Object.getOwnPropertyDescriptor` gives undefined), not listed, `hasOwnProperty` false, and
//!   deleting it changes nothing. An accessor there would keep every property add from being
//!   cached. `{ __proto__: p }` in a literal sets the prototype as in JS.
//! - **`debugger`** is a compile error. *Instead*: strip it (bundlers can).
//! - **A function's source text**: `String(f)` is `function () { [native code] }`: the engine
//!   keeps bytecode, not text.
//! - **What a browser or Node adds to JS** is not the engine's: `setTimeout`, `setInterval`,
//!   `queueMicrotask`, `TextEncoder`, `TextDecoder`, `fetch`, `URL`, `atob`, `require`, `process`
//!   are all `undefined`. `console` has `log`, `error`, `warn`, `info` and `debug`, and prints to
//!   the process's stdout and stderr. Promise reactions run when the host says
//!   ([`Context::run_jobs`](crate::Context::run_jobs)). *Instead*: the host defines what its
//!   programs need as native functions ([`Context::function`](crate::Context::function)); a timer
//!   is the host's loop calling a [`Callback`](crate::Callback); `queueMicrotask` a native function
//!   that calls [`Context::enqueue_job`](crate::Context::enqueue_job).
//! - **`console` and objects**: an object prints as Node's inspector shows it (`{ a: 1 }`,
//!   `Map(1) { 'a' => 1 }`, `[Circular *1]`, depth 2), as do `%o` and `%O`; what is left out is
//!   `[util.inspect.custom]`, iterator previews (`[Map Entries]`) and `%o`'s hidden entries of
//!   functions and typed arrays.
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
//!   configurable, a `length` made read-only on its own *(each throws a TypeError)*; more than
//!   2^24 holes added by one write or `length` *(throws a RangeError)*. Freezing, sealing and
//!   `preventExtensions` of a whole array work; holes work. `Array.prototype` is a plain object
//!   (`Array.isArray(Array.prototype)` is false).
//! - **The temporal dead zone across functions**: a function that runs before the declaration of
//!   a `let` / `const` it reads from outside, of the module or of an enclosing function, gets
//!   `undefined` (a typed one: its zero), not a ReferenceError, and a write goes to the binding,
//!   which its declaration then initialises over (JS throws for both). A read or
//!   write in the binding's own function throws, as in JS. The binding is a module slot or a
//!   cell made at the start of its block, which a check on every read from another function
//!   would cost (`compile/scope.rs`, "The temporal dead zone").
//! - **The global object as `this`**: `this` at a script's top level is `undefined`, where JS
//!   gives the global object. *Instead*: `globalThis`.
//! - **A `String` wrapper** (`new String("ab")`) has no index properties: `[0]` is `undefined`.
//! - Some Proxy invariants, a part of the early errors, `Number.parseInt !== parseInt`; an error
//!   message names the value where V8 names the expression (`5 is not a function`), and assigning
//!   a `const` is a compile error rather than a TypeError when it runs.
//!
//! The repository's regression cases marked `@skip` are these, one each, with node's answer.
//!
//! # Forms that throw
//!
//! Each throws where the program asks for it, with the message `<what> is not supported by this
//! engine`:
//!
//! - a TypeError: an accessor as an array's element, an array's element given attributes other
//!   than the defaults, an array's `length` made read-only alone (`Object.defineProperty`,
//!   `Object.defineProperties`, `Reflect.defineProperty`); in a realm without promises (an
//!   embedder's own realm, not this crate's), an async function's call and `for await` over a
//!   sync iterable;
//! - a RangeError: more than 2^24 holes added to an array at once (`a[n] = v` far past the end, a
//!   long `length`, `new Array(n)`); an array of 2^31 - 2^16 elements or more; an `i32` loop
//!   counter tested against a `length` that steps past 2^31 - 1 (an object's `length` the program
//!   made that large; in JS the counter would go on as a number); more than 2^31 symbols.
//!
//! The compiler refuses what it can see ahead: a function that captures more than 255 variables,
//! or that needs more than 250 registers, is a compile error that says so.
//!
//! # Memory
//!
//! - **A size a program chooses** that the system refuses is the RangeError JS engines raise,
//!   with the operation left undone: a buffer's bytes (`new ArrayBuffer(n)`, `new
//!   Float64Array(n)`: "Array buffer allocation failed"), an array's elements grown past the
//!   memory ("Array allocation failed: out of memory", the array as it was), a string built or
//!   joined (`repeat`, `join`, `+`, `JSON.stringify`: "Invalid string length").
//! - **The engine's own allocations** are small and made in the middle of an operation (a page
//!   of the heap, an object's slots, a shape): when the system refuses one, no exception can be
//!   raised without leaving the operation half done. The engine calls the host's handler
//!   ([`Engine::on_out_of_memory`](crate::Engine::on_out_of_memory)), which may report and end
//!   the process its own way; after it, or without one, the process ends as on any Rust
//!   allocation failure (`std::alloc::handle_alloc_error`: an alloc error hook the host set, or
//!   a message and an abort). An allocation the builtins make through Rust's collections (a
//!   `Map`'s table, an array a builtin collects before it makes it) fails that way directly.
//! - **No limit of its own**: the engine collects cycles but refuses no request the system grants,
//!   per context or per engine. *Instead*: programs nobody vetted run in a child process with the
//!   operating system's limits (the repository's `tsun-dev`, built with its `mem-limit` feature,
//!   ends past `TSUN_MAX_MB` through a global allocator: the way a host does it too).
//!
//! # Internal errors
//!
//! A bug of the engine's (an invalid opcode reached, a closure cell read as a value), or a host
//! that broke a rule of the API the types cannot express (a C context handle used after nothing
//! of its context was left), is a Rust panic with what went wrong as its message: what a Rust host
//! expects of a bug. A panic that leaves the interpreter while JS runs leaves frames and counts
//! behind it, so from then on the engine is broken: every call into it panics ("the engine was
//! left broken by an internal error"), dropping it frees nothing, and no other engine can be made
//! in the process ([`Error::EngineExists`](crate::Error::EngineExists)). Values the host still
//! holds may be dropped.
//!
//! - **Through this API**, in a host built with `panic = "unwind"`, the panic reaches the host's
//!   call into the engine (`Context::eval`, `Value::call`, ...), where `catch_unwind` takes it: a
//!   host that must go on reports it and runs nothing of the engine again (a game exits, a server
//!   restarts its process). A native function's frame cannot pass it on (the engine calls it
//!   through `extern "C"`), so an internal error in the JS a native function called back into
//!   aborts the process. With `panic = "abort"` (this workspace's release profile) any panic
//!   aborts at once.
//! - **Through the C API** a panic never crosses `extern "C"`: an internal error aborts the
//!   process, after its message on stderr.
//! - A native function's own panic is no internal error: it is carried through the JS below it
//!   as an `Error` and resumed at the host's call (the crate's front page, "What keeps it sound").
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
//! - **No time limit** per context or per engine: a loop that never ends runs until the process is
//!   stopped. *Instead*: programs nobody vetted run in a child process. The only budget is the
//!   native stack's ([`Engine::set_stack_budget`](crate::Engine::set_stack_budget)).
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
