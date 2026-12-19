//! tsundere: a TypeScript interpreter in Rust. This crate is the engine's library, the one a
//! program depends on: TypeScript or JavaScript compiled to a verified bytecode file, and the
//! engine that runs it inside a Rust program, with the host's own functions, objects and bytes.
//! The crates behind it (`tsundere-core`, `tsundere-compiler`, `tsundere-builtins`,
//! `tsundere-regexp`, `tsundere-jit`) are published only because this one needs them; they promise
//! nothing, and what is here is the promise.
//!
//! **Nightly Rust only: `nightly-2026-11-18`**, the nightly the engine is tested with. It uses
//! features stable Rust does not have yet, guaranteed tail calls for the interpreter's dispatch
//! among them, and a dependency's `rust-toolchain.toml` does not choose your compiler, so pin it in
//! your project:
//!
//! ```toml
//! # rust-toolchain.toml, beside your Cargo.toml
//! [toolchain]
//! channel = "nightly-2026-11-18"
//! ```
//!
//! On stable Rust or an older nightly the build stops at once with that advice (the build script
//! of `tsundere-core`); a newer nightly builds it with no promise (it did through
//! `nightly-2026-12-04`: the unstable features it uses can change).
//!
//! Before "X does not work": [`limits`], what the engine leaves out and why (`import`, `eval`,
//! `Intl`, sloppy mode, shared memory, ...), the forms it cannot represent yet (each an error the
//! program can catch: nothing a program does ends the process), memory, internal errors, and the
//! limits of the embedding (one engine per process, one thread at a time, no time limit). Tests and libraries share the
//! process's engine: [`Engine::shared`] ("Writing tests", below).
//!
//! # Run a script
//!
//! An [`Engine`] is the VM with the builtins (`console`, `Math`, `JSON`, promises, typed arrays,
//! ...). Programs run in a [`Context`] of it: a global object and builtins of its own. A script
//! is one program: a bundler has linked its modules (the engine has no `import`). Its top-level
//! declarations are its own; what it shares with the host and with later programs it puts on the
//! global object.
//!
//! ```
//! use tsundere_vm::Engine;
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let engine = Engine::new()?;
//! let ctx = engine.context();
//! ctx.eval("function area(w: f64, h: f64): f64 { return w * h; }\nglobalThis.size = area(3, 1.5);", "app.ts")?;
//! assert_eq!(ctx.global().get(&ctx, "size")?.as_number(), Some(4.5));
//!
//! // What a program throws comes back as the exception, with its stack.
//! let err = ctx.eval("function f() {\n  throw new Error('no');\n}\nf();", "app.js").unwrap_err();
//! assert_eq!(err.to_string(), "Uncaught Error: no");
//! let tsundere_vm::Error::Thrown(e) = err else { unreachable!() };
//! assert_eq!(e.message(), "no");
//! assert_eq!(e.stack(), Some("    at f (app.js:2:3)\n    at app.js:4:1"));
//! # Ok(())
//! # }
//! ```
//!
//! A program can also be compiled once into a bytecode file ([`compile`], [`Program`]), which a
//! host loads with no compiler at all: verified when it is loaded, then run any number of times.
//!
//! ```
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! use tsundere_vm::{Engine, Program};
//! let bytes = tsundere_vm::compile("globalThis.greeting = 'hi';", "app.js")?.to_bytes();
//! // ... written to a file, shipped, read back:
//! let program = Program::from_bytes(&bytes)?;
//! let engine = Engine::new()?;
//! let ctx = engine.context();
//! ctx.run(&program)?;
//! assert_eq!(ctx.global().get(&ctx, "greeting")?.to_string(&ctx)?, "hi");
//! # Ok(())
//! # }
//! ```
//!
//! # Expose a function
//!
//! A native function is a Rust closure or `fn` of typed parameters ([`Context::function`]): each
//! argument converted by its type, the result made into a value, an `Err` thrown ("Typed
//! functions", below, has the rules). One that takes its arguments as they are, any number of
//! them, gets the context, `this` and the arguments ([`Context::function_untyped`]). Put it
//! where JS finds it, the global object for instance.
//!
//! ```
//! use std::{cell::RefCell, rc::Rc};
//! use tsundere_vm::{Engine, Throw, Value};
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let engine = Engine::new()?;
//! let ctx = engine.context();
//! let sqrt = ctx.function("sqrt", |x: f64| if x >= 0.0 { Ok(x.sqrt()) } else { Err(Throw::range_error("sqrt of a number >= 0")) });
//! let lines = Rc::new(RefCell::new(Vec::new()));
//! let out = lines.clone();
//! let log = ctx.function_untyped("log", 1, move |ctx, _this, args| {
//!     let mut line = Vec::new();
//!     for a in args {
//!         line.push(a.to_string(ctx)?); // `?` throws on what a conversion threw
//!     }
//!     out.borrow_mut().push(line.join(" "));
//!     Ok(Value::undefined())
//! });
//! let global = ctx.global();
//! global.set(&ctx, "log", log)?;
//! global.set(&ctx, "sqrt", sqrt)?;
//! ctx.eval("log('a', 1 + 1, sqrt(16)); try { sqrt(-1) } catch (e) { log(e.name) }", "app.js")?;
//! assert_eq!(*lines.borrow(), ["a 2 4", "RangeError"]);
//! # Ok(())
//! # }
//! ```
//!
//! Or put it in a bridge ([`Context::bridge`]): a program imports it by name (`import { sqrt }
//! from "host:math"`), the engine links the import when the program is loaded (a function the
//! host lacks, a declared signature that does not match: the program does not run, and the error
//! says each), and a call of it looks nothing up ([`Bridge`] has an example; the repository's
//! docs/host-imports.md).
//!
//! # Typed functions
//!
//! A typed function's parameters say what each argument is converted into, once, by the rules
//! below: the host writes no decoding, and the function carries its [`Signature`] (what compiled
//! code will read to call it with the numbers in registers). The rules are those of JS's own
//! conversions, so a typed function answers as a JS function that converted its arguments would.
//!
//! | Parameter | Takes | Converted by |
//! |---|---|---|
//! | `f64` | any value | ToNumber: a number as it is, a string parsed, `undefined` NaN, `null` / `false` 0, an object through its `valueOf` (JS runs; what it throws is thrown on); a symbol or a BigInt a TypeError |
//! | `f32` | any value | as `f64`, then the nearest single (past its range an infinity) |
//! | `i32` `u32` `i16` `u16` `i8` `u8` | any value | as `f64`, then ToInt32 / ToUint32 / ...: the integer part modulo 2^N (`u8` of 300 is 44, of -1 is 255), NaN and the infinities 0 |
//! | `i64` `u64` | any value | as `f64`, then toward zero, saturating at the type's ends, NaN 0 |
//! | `bool` | any value | ToBoolean (never throws) |
//! | `&str`, `String`, `&CStr` | any value | ToString: a string as it is (`&str` lent where the string keeps ASCII text, with no copy; `&CStr` copied with a NUL after it, on the stack up to 127 bytes, for a C function's `const char*`: a NUL inside ends it there), an object through its `toString`; a symbol a TypeError |
//! | `Value`, `&Value` | any value | none |
//! | `Option<T>` | any value | `None` for a missing argument, `undefined` and `null`; `T`'s rule otherwise |
//! | `&[T]`, `&mut [T]` (`T` an [`Elem`]) | a typed array of `T` (`Float32Array` for `f32`, `BigInt64Array` for `i64`; for `u8` a `Uint8Array`, a `Uint8ClampedArray` or an `ArrayBuffer`) | its elements lent for the call, borrowed by buffer as [`Value::with_bytes`] lends them: no JS runs meanwhile, and a buffer lent mutably once and anywhere else in the call is a TypeError |
//! | `Vec<T>` (`T` an [`Elem`]) | a typed array of `T`, as `&[T]` takes one | its elements copied when the arguments are converted: nothing is lent, so the closure may run JS |
//! | [`List<T>`] (`T` a number type, `bool`, `String`, `Value`, an `Option` of one: a [`ListItem`]) | an array, a typed array, any other object with a `length` | each element by `T`'s rule, in order, copied (reading a hole or an array-like's index, or converting an element, may run JS); a primitive is refused, as is an element `T` refuses (`sum: element 1 of argument 1 is a symbol, not a number`) |
//! | [`Callback<A, R>`] | a function | kept for later calls |
//! | [`Persistent`] | any value | kept |
//! | `T` a [`Struct`] | an object | an instance's fields, an array's elements, or `v.x ?? v[0]` per field |
//! | `&T` (`T` declared with [`host_type!`]) | an instance of a [`Class<T>`] | its `T` lent, the object held |
//! | `&Context` | nothing | the context the function was made in |
//! | [`This<P>`] | `this` | `P`'s rule |
//! | [`Rest`] | the arguments from its place on | none |
//!
//! - **Arguments.** Every parameter that is not an `Option` is required: a call with fewer
//!   arguments than the last of them is a TypeError naming the function and the counts, or, with
//!   [`Missing::Empty`] ([`Context::function_with`]), answers the result type's empty value
//!   without the call. Arguments past the parameters are ignored, as in JS. The function's
//!   `length` is the count it requires.
//! - **Refusals** are TypeErrors that name the function and the argument (`setPosition: argument
//!   2 is a symbol, not a number`); what a conversion's JS throws is thrown as it is.
//! - **Order.** The arguments are converted first, in order (a conversion may run JS), then the
//!   views are lent, then the closure runs, then the views are given back and its result is made
//!   (a [`make`] may run JS). A result that may borrow what the call was lent is made before the
//!   views are given back, with no JS: text (a `fn` can return a `&str` in a view's bytes), an
//!   error type of the host's, a tuple holding either.
//! - **While a view is lent** the closure may make values ([`Context::object`], `array`,
//!   `string`, `array_of`, `object_of`, `typed_array`, `build`, `name`), read what they are
//!   ([`Value::array_len`], `as_number`, `with_str`, an array's element that is there) and define
//!   their properties ([`Value::define`]); what can run JS (`set`, `call`, a `get` by name, a
//!   conversion of an object) panics, as for [`Value::with_bytes`].
//! - **Cost.** A function whose parameters are all numbers, booleans and `&Context` has a fast
//!   entry: the interpreter and compiled code call it with the arguments as they are, no window
//!   read and no trampoline, and it converts them by the rules above, taking an argument of
//!   another kind (an object, a string) to the ordinary call, so the answers are the same either
//!   way. Its result may be of any type. Any other function is called the ordinary way
//!   (the repository's docs/native-calls.md).
//!
//! | Result | Is |
//! |---|---|
//! | `()` | undefined |
//! | `bool`, the numbers | a boolean, a number (an `i64` past 2^53 rounded) |
//! | `String`, `&str`, `Box<str>`, `Cow<str>`, `&CStr` | a string (a C string's bytes that are not UTF-8 replaced) |
//! | `Value` | itself |
//! | `Option<T>` | `None` null, `Some(t)` `t`'s |
//! | `Result<T, E>` (`E` an [`IntoThrow`]: [`Throw`], `Exception`, `Value`, `Error`, `String`, ...) | `t`'s, or `e` thrown |
//! | `[T; N]`, `Vec<T>`, `Box<[T]>` (`T` an [`Elem`]) | a new typed array of `T` (`[f32; 2]` a `Float32Array` of 2) |
//! | [`List<T>`] (`T` a result type) | a new plain array, each element by `T`'s rule |
//! | a tuple of results (up to four) | a new array |
//! | `T` a [`Struct`] | an instance of the class named ([`Context::struct_class`]: a class of those `f64` / `i32` fields), else an object of the fields |
//! | [`Make`] ([`make`]), [`Persistent`], [`Callback`] | the value made in the call's context, or kept |
//!
//! So `Vec<f32>` is a `Float32Array` both ways and `List<f32>` a plain array both ways.
//!
//! A closure's result cannot borrow what the closure was lent, its context included (Rust gives a
//! closure's parameters lifetimes of their own and cannot tie the result to them): a value it
//! makes is a [`make`], what it throws a [`Throw`] (which `?` converts an [`Exception`] into).
//! A `fn` names the lifetime and returns a `Value` or an `Exception` as it is.
//!
//! ```
//! use tsundere_vm::{Context, Engine, Exception, Value};
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! fn label<'e>(ctx: &Context<'e>, id: u32, name: &str) -> Result<Value<'e>, Exception<'e>> {
//!     ctx.string(&format!("{name}#{id}"))
//! }
//! let engine = Engine::new()?;
//! let ctx = engine.context();
//! let g = ctx.global();
//! g.set(&ctx, "label", ctx.function("label", label))?;
//! // A view written in place, a vector out.
//! g.set(&ctx, "scale", ctx.function("scale", |k: f32, xs: &mut [f32]| xs.iter_mut().for_each(|x| *x *= k)))?;
//! g.set(&ctx, "cross", ctx.function("cross", |a: &[f32], b: &[f32]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]))?;
//! ctx.eval(
//!     "const v = new Float32Array([1, 2, 3]); scale(2, v);\
//!      globalThis.out = [label(7, 'node'), v.join(), cross(new Float32Array([1, 0, 0]), new Float32Array([0, 1, 0])).join()].join(' ');",
//!     "app.js",
//! )?;
//! assert_eq!(g.get(&ctx, "out")?.to_string(&ctx)?, "node#7 2,4,6 0,0,1");
//! // Two buffers, one read and one written; the same buffer twice so is refused, nothing called.
//! g.set(&ctx, "copy", ctx.function("copy", |dst: &mut [f32], src: &[f32]| dst.copy_from_slice(src)))?;
//! let e = ctx.eval("const w = new Float32Array(3); copy(w, new Float32Array([1, 2, 3])); copy(w, w);", "app.js").unwrap_err();
//! assert_eq!(e.to_string(), "Uncaught TypeError: copy: argument 2 views a buffer another argument views, and one of the two is written");
//! # Ok(())
//! # }
//! ```
//!
//! A function lent a buffer still builds what it returns, and a copy or a plain array lends
//! nothing:
//!
//! ```
//! use tsundere_vm::{Context, Engine, Exception, List, TypedArrayKind, Value};
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! fn measure<'e>(ctx: &Context<'e>, px: &[u8]) -> Result<Value<'e>, Exception<'e>> {
//!     let o = ctx.object();
//!     o.define(ctx, "max", px.iter().copied().max().unwrap_or(0) as i32)?;
//!     o.define(ctx, "head", ctx.typed_array(TypedArrayKind::Uint8, &px[..px.len().min(2)])?)?;
//!     Ok(o)
//! }
//! let engine = Engine::new()?;
//! let ctx = engine.context();
//! let g = ctx.global();
//! g.set(&ctx, "measure", ctx.function("measure", measure))?;
//! g.set(&ctx, "total", ctx.function("total", |xs: Vec<f32>| xs.iter().sum::<f32>()))?;
//! g.set(&ctx, "doubled", ctx.function("doubled", |xs: List<f64>| xs.iter().map(|x| x * 2.0).collect::<List<f64>>()))?;
//! ctx.eval("globalThis.r = [JSON.stringify(measure(new Uint8Array([3, 9, 4]))), total(new Float32Array([1, 2])), doubled([1, '2']).join()].join(' ');", "app.js")?;
//! assert_eq!(g.get(&ctx, "r")?.to_string(&ctx)?, r#"{"max":9,"head":{"0":3,"1":9}} 3 2,4"#);
//! # Ok(())
//! # }
//! ```
//!
//! A JS function kept for later is a [`Callback`]: typed arguments and result, and a distinct
//! answer for a function whose context the host has dropped since ([`CallError::ContextGone`]).
//! A Rust type that is the value of a class of numbers (its fields `f64` / `i32`) implements
//! [`Struct`].
//!
//! # Call JS
//!
//! A function of the program is a [`Value`]: read it from where the program put it (the global
//! object, an object a native function was given) and
//! [`call`](Value::call) it. Objects are read and written with [`get`](Value::get) and
//! [`set`](Value::set) by a name, an index or a key value.
//!
//! ```
//! use tsundere_vm::{Engine, Value};
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let engine = Engine::new()?;
//! let ctx = engine.context();
//! ctx.eval("globalThis.hit = (target, damage) => { target.hp -= damage; return target.hp > 0; };", "game.js")?;
//! let hit = ctx.global().get(&ctx, "hit")?;
//! let orc = ctx.object();
//! orc.set(&ctx, "hp", 10)?;
//! let alive = hit.call(&ctx, &Value::undefined(), &[orc.clone(), 4.into()])?;
//! assert_eq!(alive.as_bool(), Some(true));
//! assert_eq!(orc.get(&ctx, "hp")?.as_number(), Some(6.0));
//! # Ok(())
//! # }
//! ```
//!
//! # Contexts
//!
//! An engine runs any number of [`Context`]s, each a global object and builtins of its own over
//! one heap: a host that swaps projects gives each one a context, and values pass between them.
//!
//! A JS function belongs to the context its program ran in. It reads that context's globals
//! whoever calls it, and what the host runs of it runs in that context, whichever context the
//! host names: a call or a `new` ([`Value::call`], [`Value::construct`]), a getter, a setter or a
//! `toString` one of the host's operations runs. What it makes then has its context's builtins. A
//! generator or an async function resumes in its own context, and a job (a promise's reaction)
//! runs in the context of the code that queued it. A native function is given the context it was
//! made in.
//!
//! What is left of the difference from JS: a call from JS to a function of another context keeps
//! the caller's context current. The function still reads its own globals, but what is made while
//! it runs (an array literal, a closure, an error the engine throws) has the caller's builtins,
//! where JS would make it with the function's realm.
//!
//! A context the host drops makes its functions late callbacks: the host's call of one does not
//! run it (the error's [`context_freed`](Exception::context_freed) says so), its jobs are dropped,
//! and called from JS one reads no globals. A host's queue of callbacks tells one before it calls
//! ([`Value::context_id`], [`Context::is_live`]) and drops it quietly:
//!
//! ```
//! use tsundere_vm::{Engine, Value};
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let engine = Engine::new()?;
//! let shell = engine.context();
//! let project = engine.context();
//! project.eval("globalThis.title = 'one'; globalThis.onTick = () => title;", "project.js")?;
//! let on_tick = project.global().get(&project, "onTick")?;
//! // Called through any context, it reads its own globals.
//! assert_eq!(on_tick.call(&shell, &Value::undefined(), &[])?.to_string(&shell)?, "one");
//! // The project is swapped out: its callback is late.
//! drop(project);
//! assert!(on_tick.context_id().is_some_and(|id| !shell.is_live(id)));
//! assert!(on_tick.call(&shell, &Value::undefined(), &[]).unwrap_err().context_freed());
//! # Ok(())
//! # }
//! ```
//!
//! # Lists, text and names
//!
//! What a host reads and makes most has calls of its own that cross into the engine once (or
//! not at all): an array's length and its numbers ([`Value::array_len`],
//! [`Value::read_numbers`], [`Value::elements`]), a string's text lent with no copy
//! ([`Value::with_str`]), arrays and objects made at once ([`Context::array_of`],
//! [`Context::object_of`]), JSON both ways ([`Context::parse_json`], [`Value::to_json`]), a whole
//! value read into the host's own form in one call ([`Value::walk`]) and made from it in one
//! ([`Context::build`], the next section). A property name used again and again is interned once
//! ([`Context::name`]), a [`Name`] that finds the property with no text looked up.
//!
//! ```
//! use tsundere_vm::{Engine, Value};
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let engine = Engine::new()?;
//! let ctx = engine.context();
//! let (x, y, label) = (ctx.name("x"), ctx.name("y"), ctx.name("label"));
//! ctx.eval("globalThis.path = [0, 0, 3, 4]; globalThis.point = { x: 1, y: 2, label: 'A' };", "app.js")?;
//! let g = ctx.global();
//! // Numbers straight into the host's memory.
//! let path = g.get(&ctx, "path")?;
//! let mut xy = vec![0.0; path.array_len().unwrap_or(0) as usize];
//! path.read_numbers(&ctx, &mut xy)?;
//! assert_eq!(xy, [0.0, 0.0, 3.0, 4.0]);
//! // Names interned once, text lent.
//! let point = g.get(&ctx, "point")?;
//! let (px, py) = (point.get(&ctx, x)?.to_number(&ctx)?, point.get(&ctx, y)?.to_number(&ctx)?);
//! assert_eq!(point.get(&ctx, label)?.with_str(|s| s == "A"), Some(true));
//! // A result for JS, made at once.
//! let moved = ctx.object_of([(x, Value::from(px + 1.0)), (y, (py + 1.0).into()), (label, ctx.string("B")?)])?;
//! assert_eq!(moved.to_json(&ctx)?.as_deref(), Some(r#"{"x":2,"y":3,"label":"B"}"#));
//! # Ok(())
//! # }
//! ```
//!
//! # A whole value, both ways
//!
//! A host whose data has a form of its own (a tree of its values, a packed buffer) crosses with
//! the whole of it in one entry into the engine each way. [`Value::walk`] reads a value out: its
//! events ([`Visit`]) in order, to a visitor. [`Context::build`] makes one: the host's driver
//! gives a [`Builder`] the same events (a value; an array, its elements, its end; an object, each
//! member's name and value, its end), and each container is made at once when it ends. The
//! driver is any code, a recursive walk of a tree or a flat loop over bytes; it may not enter
//! the engine while it runs (that panics), and no JS runs under it, so it may hold borrows of
//! the host's data throughout.
//!
//! ```
//! use tsundere_vm::{BuildFailed, Engine, Visit};
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! /// A host's own form of a value: a flat list of events.
//! enum Event { Num(f64), Str(String), Arr(u32), Obj, Key(String), End, Other }
//!
//! let engine = Engine::new()?;
//! let ctx = engine.context();
//! let v = ctx.parse_json(r#"{"id": 7, "tags": ["a", "b"], "pos": {"x": 1.5}}"#)?;
//! // Out, in one walk.
//! let mut events = Vec::new();
//! v.walk(&ctx, |x| -> Result<(), ()> {
//!     events.push(match x {
//!         Visit::Number(n) => Event::Num(n),
//!         Visit::String(s) => Event::Str(s.to_owned()),
//!         Visit::Array(n) => Event::Arr(n),
//!         Visit::Object => Event::Obj,
//!         Visit::Key(k) => Event::Key(k.to_owned()),
//!         Visit::End => Event::End,
//!         _ => Event::Other,
//!     });
//!     Ok(())
//! })
//! .map_err(|_| "walk")?;
//! // In, in one build: a loop over the list.
//! let copy = ctx
//!     .build(|b| -> Result<(), BuildFailed> {
//!         for e in &events {
//!             match e {
//!                 Event::Num(n) => b.number(*n)?,
//!                 Event::Str(s) => b.string(s)?,
//!                 Event::Arr(n) => b.array(*n)?,
//!                 Event::Obj => b.object()?,
//!                 Event::Key(k) => b.key_str(k)?,
//!                 Event::End => b.end()?,
//!                 Event::Other => b.null()?,
//!             }
//!         }
//!         Ok(())
//!     })
//!     .map_err(|e| format!("{e:?}"))?;
//! assert_eq!(copy.to_json(&ctx)?, v.to_json(&ctx)?);
//! # Ok(())
//! # }
//! ```
//!
//! What a build makes is what a literal would: an object's members are defined, not set (no
//! setter of `Object.prototype` runs, `__proto__` is a member as any other), a name given twice
//! keeps its first place and its last value, and an array has every element it was given. Besides
//! data, a build takes a value that exists ([`Builder::value`]: a function, a value a
//! [`Persistent`] keeps), a new error ([`Builder::error`]), bytes as a typed array or an
//! ArrayBuffer ([`Builder::bytes`]), and JSON text, which the engine's own parser parses in place
//! ([`Builder::json`]).
//!
//! Objects of the same names in the same order share one shape, as literals of one place do: a
//! name as a [`Name`] ([`Builder::key`]) costs nothing to look up, and the shape a list of names
//! leads to is found once and kept by the engine (for any number of lists, the most recent few
//! hundred), so the thousandth object of a list costs its cell and its stores. Containers nest
//! [`Builder::DEPTH`] levels deep at most, unless the driver says otherwise
//! ([`Builder::limit_depth`]).
//!
//! # A host class
//!
//! A JS object can own a Rust value: an instance of a [`Class`]. The value is dropped when JS
//! and the host are done with the object; that is how a host hands out its native resources
//! ("owned handles"), with no `dispose()`. Methods and accessors on the class's prototype are
//! typed functions whose first parameter is the instance's Rust value.
//!
//! ```
//! use std::cell::Cell;
//! use tsundere_vm::{Engine, make};
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! struct Sprite {
//!     x: Cell<f64>,
//! }
//!
//! let engine = Engine::new()?;
//! let ctx = engine.context();
//! let sprite = ctx.class::<Sprite>("Sprite");
//! sprite.getter(&ctx, "x", |s: &Sprite| s.x.get());
//! sprite.method(&ctx, "moveBy", |s: &Sprite, dx: f64| s.x.set(s.x.get() + dx));
//! // A factory for JS: a `Class` is `Copy`, a native function keeps it; the instance is made in
//! // the call's context.
//! let new = ctx.function("sprite", move |x: Option<f64>| make(move |ctx| sprite.wrap(ctx, Sprite { x: Cell::new(x.unwrap_or(0.0)) })));
//! ctx.global().set(&ctx, "sprite", new)?;
//! ctx.eval("const s = sprite(1); s.moveBy(2); globalThis.s = s; globalThis.text = String(s) + ' ' + s.x;", "app.js")?;
//! let s = ctx.global().get(&ctx, "s")?;
//! assert_eq!(s.downcast(sprite).map(|s| s.x.get()), Some(3.0));
//! assert_eq!(ctx.global().get(&ctx, "text")?.to_string(&ctx)?, "[object Sprite] 3");
//! # Ok(())
//! # }
//! ```
//!
//! # What keeps it sound
//!
//! - **Lifetimes.** A [`Value`], a [`Context`] and an [`Exception`] borrow their [`Engine`]:
//!   none outlives it, and the engine is not dropped while one exists. None leaves the engine's
//!   thread (`!Send`). One engine exists at a time, so every live value is the live engine's.
//!   A value is an owned count, so the object it holds lives while the value does, whatever JS
//!   does meanwhile.
//! - **Native functions** are `'static` closures: they own their state and cannot capture a
//!   `Value` (a [`Persistent`] keeps one past a scope), but of an engine leaked for the process
//!   ([`Engine::leak`]), whose values are `'static`; one held so is a root, as a `Persistent`'s
//!   value is (the collector does not see through it). They are `Fn` and the context's methods
//!   take `&self`, since a native function can be called again from inside itself (it calls JS
//!   that calls it): state that changes is in a `Cell` or a `RefCell`, whose borrow rules hold
//!   across the re-entry.
//! - **Host values** are shared, as an `Rc`'s ([`Value::downcast`] gives `&T`): a host value that
//!   changes uses interior mutability. It is dropped once, when the engine frees its object; its
//!   `Drop` cannot enter the engine (that aborts: the engine is in the middle of a free).
//! - **Bytes** of a buffer are lent to a closure ([`Value::with_bytes`]); while they are, nothing
//!   that can run JS (which could write them) may be asked of the engine, which panics instead
//!   (what runs none is allowed: making values, defining their properties). They are borrowed by
//!   buffer, as a `RefCell` is: a buffer read while another is written, not while the same one
//!   is. [`Value::raw_bytes`] gives the pointer itself, for code that takes one, under the same
//!   rules, kept by hand. A typed function's views (`&[f32]`, `&mut [u8]`) are lent by the same
//!   rules for its call, and what it was lent (views, text, values, its context) cannot outlive
//!   the call: its parameters are higher-ranked, as an untyped function's arguments are. They are
//!   given back before its result is made when the result's type cannot hold a borrow of them (a
//!   [`make`]'s closure is `'static`), and after it otherwise.
//! - **Leaf functions** ([`FunctionOptions::leaf`]) promised not to enter the engine: an entry
//!   while one runs panics.
//! - **Walks and builds** run the host's code inside one entry into the engine: a walk's visitor
//!   ([`Value::walk`]) and a build's driver ([`Context::build`]) may not enter it again (anything
//!   of a context or the engine that would panics), and a context either drops is freed when the
//!   entry returns.
//! - **Panics** in a native function never unwind through the interpreter: the closure's panic
//!   is caught, thrown into JS as an `Error` (so the JS below it unwinds, its `finally` blocks
//!   run), and resumed (`resume_unwind`) when control comes back to the host's outermost call
//!   into the engine, even if JS caught the error. A panic of the engine's own (an internal
//!   error: a bug) is no native function's: it breaks the engine ([`limits`], "Internal
//!   errors"). A host value's `Drop` that panics, or a
//!   release of host memory that does, aborts the process: those run while the engine frees,
//!   where nothing can unwind. The workspace's release profile is `panic = "abort"`, where any
//!   panic ends the process at once; this catching is what a `panic = "unwind"` build (a test)
//!   relies on.
//!
//! What the compiler refuses, for each of these:
//!
//! ```compile_fail,E0597
//! // A value outliving its engine.
//! let v;
//! {
//!     let engine = tsundere_vm::Engine::new().unwrap();
//!     let ctx = engine.context();
//!     v = ctx.object();
//! }
//! drop(v);
//! ```
//!
//! ```compile_fail,E0505
//! // The engine dropped while a value lives (the value's own drop comes after it).
//! let engine = tsundere_vm::Engine::new().unwrap();
//! let ctx = engine.context();
//! let v = ctx.object();
//! drop(ctx);
//! drop(engine);
//! ```
//!
//! ```compile_fail,E0277
//! // A value sent to another thread.
//! let engine = tsundere_vm::Engine::new().unwrap();
//! let ctx = engine.context();
//! let v = ctx.object();
//! std::thread::scope(|s| {
//!     s.spawn(move || drop(v));
//! });
//! ```
//!
//! ```compile_fail,E0277
//! // The engine sent to another thread.
//! fn send<T: Send>(_: T) {}
//! send(tsundere_vm::Engine::new().unwrap());
//! ```
//!
//! ```compile_fail,E0597
//! // A native function keeping a value of its engine.
//! let engine = tsundere_vm::Engine::new().unwrap();
//! let ctx = engine.context();
//! let v = ctx.object();
//! ctx.function_untyped("f", 0, move |_, _, _| Ok(v.clone()));
//! ```
//!
//! ```compile_fail,E0597
//! // A typed function keeping a value of its engine.
//! let engine = tsundere_vm::Engine::new().unwrap();
//! let ctx = engine.context();
//! let v = ctx.object();
//! ctx.function("f", move |x: f64| { let _ = &v; x });
//! ```
//!
//! ```compile_fail,E0521
//! // A native function smuggling out a value it was given.
//! use std::cell::RefCell;
//! use tsundere_vm::Value;
//! let engine = tsundere_vm::Engine::new().unwrap();
//! let ctx = engine.context();
//! let out: &'static RefCell<Option<Value>> = Box::leak(Box::new(RefCell::new(None)));
//! ctx.function_untyped("f", 1, |_, _, args| {
//!     *out.borrow_mut() = Some(args[0].clone());
//!     Ok(Value::undefined())
//! });
//! ```
//!
//! ```compile_fail,E0521
//! // A typed function keeping the text it was lent beyond its call.
//! use std::cell::RefCell;
//! let engine = tsundere_vm::Engine::new().unwrap();
//! let ctx = engine.context();
//! let out: &'static RefCell<Option<&'static str>> = Box::leak(Box::new(RefCell::new(None)));
//! ctx.function("f", |s: &str| { *out.borrow_mut() = Some(s); });
//! ```
//!
//! ```compile_fail,E0521
//! // A typed function keeping a view of a buffer beyond its call.
//! use std::cell::RefCell;
//! let engine = tsundere_vm::Engine::new().unwrap();
//! let ctx = engine.context();
//! let out: &'static RefCell<Option<&'static mut [f32]>> = Box::leak(Box::new(RefCell::new(None)));
//! ctx.function("f", |v: &mut [f32]| { *out.borrow_mut() = Some(v); });
//! ```
//!
//! ```compile_fail,E0521
//! // A `make` keeping a view its function was lent: its closure runs once the views are given
//! // back, and owns what it captures.
//! use tsundere_vm::{Context, Make, Value, make};
//! fn first<'a>(xs: &'a [f32]) -> Make<impl for<'b> FnOnce(&Context<'b>) -> Value<'b> + 'a> {
//!     make(move |_| Value::from(xs[0] as f64))
//! }
//! ```
//!
//! ```compile_fail,E0521
//! // A typed function keeping the value it was given.
//! use std::cell::RefCell;
//! use tsundere_vm::Value;
//! let engine = tsundere_vm::Engine::new().unwrap();
//! let ctx = engine.context();
//! let out: &'static RefCell<Option<Value<'static>>> = Box::leak(Box::new(RefCell::new(None)));
//! ctx.function("f", |v: Value| { *out.borrow_mut() = Some(v); });
//! ```
//!
//! ```compile_fail
//! // A typed closure returning what it was lent: its result cannot borrow its arguments (a
//! // closure returns a `make` of a value, or is written as a `fn`).
//! let engine = tsundere_vm::Engine::new().unwrap();
//! let ctx = engine.context();
//! ctx.function("f", |ctx: &tsundere_vm::Context| ctx.object());
//! ```
//!
//! # A host that lives as long as the process
//!
//! A runtime that keeps one engine for the life of the process leaks it ([`Engine::leak`]):
//! `&'static Engine`, whose contexts and values are `'static`. A native function can then keep
//! the engine and make contexts, run programs in them and drop contexts, its own included: a
//! launcher that swaps projects from a call of JS. A context dropped while JS runs (the one the
//! call came from, or any other) is freed when the host's outermost call returns, and until then
//! its JS below runs on; its functions are late callbacks from the drop on ("Contexts"). What the
//! leak gives up is the end: nothing the engine holds is freed at exit, no host value's `Drop`
//! runs.
//!
//! ```
//! use std::cell::RefCell;
//! use tsundere_vm::{Context, Engine};
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let engine: &'static Engine = Engine::new()?.leak();
//! thread_local! {
//!     static WORLD: RefCell<Option<Context<'static>>> = const { RefCell::new(None) };
//! }
//! let shell = engine.context();
//! let launch = shell.function("launch", move |source: &str| -> Result<(), tsundere_vm::Throw> {
//!     let project = engine.context();
//!     project.eval(source, "project.js")?;
//!     // The project before it, if any, goes (freed when this call into the engine returns).
//!     WORLD.with(|w| w.replace(Some(project)));
//!     Ok(())
//! });
//! shell.global().set(&shell, "launch", launch)?;
//! shell.eval("launch('globalThis.title = \"one\"'); launch('globalThis.title = \"two\"');", "shell.js")?;
//! WORLD.with(|w| {
//!     let w = w.borrow();
//!     let project = w.as_ref().unwrap();
//!     assert_eq!(project.global().get(project, "title").unwrap().to_string(project).unwrap(), "two");
//! });
//! # Ok(())
//! # }
//! ```
//!
//! # Threads
//!
//! The engine's runtime state (its heap, its names) is the process's, guarded by a lock that an
//! engine holds for its whole life. So one engine exists at a time, and compiling or loading a
//! file ([`compile`], [`Program::from_bytes`]) on another thread while an engine lives waits for
//! that engine to be dropped (for the shared engine, which is never dropped: for a turn of it). On
//! the engine's own thread they do not wait. A [`Program`] is plain bytes and goes anywhere.
//!
//! An engine runs on one thread at a time, not necessarily the one that made it: a host that
//! continues on another thread hands the engine over ([`Engine::adopt_thread`], with
//! [`Handover`] to carry what is `!Send`), and the lock goes with it.
//!
//! Users of one process that cannot pass an engine around (tests on threads of their own, two
//! libraries that embed the engine) share the process's: [`Engine::shared`] runs a closure with
//! it on the calling thread, one call at a time, each in contexts of its own.
//!
//! # Writing tests
//!
//! `cargo test` runs the tests of a binary on threads of one process, where a second
//! [`Engine::new`] fails while the first lives ([`Error::EngineExists`]). Each test takes a turn of
//! the shared engine instead, and makes its own context:
//!
//! ```
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! use tsundere_vm::Engine;
//!
//! // #[test]
//! // fn adds() -> Result<(), Box<dyn std::error::Error>> {
//! Engine::shared(|engine| {
//!     let ctx = engine.context();
//!     ctx.eval("globalThis.sum = 1 + 2;", "test.js")?;
//!     assert_eq!(ctx.global().get(&ctx, "sum")?.as_number(), Some(3.0));
//!     Ok(())
//! })?
//! // }
//! # }
//! ```
//!
//! The turns of the tests running at the same moment wait for each other (a turn is the closure's
//! call), and a test's context is gone when its turn ends: what one test's program does to its
//! globals and builtins the next does not see. Programs compiled outside a turn
//! ([`compile`], [`Program::from_bytes`], once in a `static` for all the tests) run in any.
//!
//! The shared engine is never dropped, so in a test binary that uses it [`Engine::new`] fails for
//! good: a test that needs an engine of its own (one it drops, to see every host value's `Drop`
//! run) goes in a test binary of its own, a file of `tests/` that makes its engines one at a time.
//!
//! # Declared types
//!
//! The engine believes some of TypeScript's annotations, and they make code faster: much faster
//! compiled by the JIT (the `dere` feature). To TypeScript they are ordinary (`f64` and `i32` are
//! aliases of `number`), so the same source type-checks with `tsc` and
//! runs anywhere. Code that declares none of them is ordinary JavaScript, neither checked nor
//! slowed.
//!
//! | Write | What it is to the engine |
//! |---|---|
//! | `x: f64`, `n: i32` on a `let` / `const`, a parameter, a result | a double, an int32, and nothing else: proven when compiled, its arithmetic on unboxed numbers. Locals that declare nothing are inferred from what flows into them. |
//! | `class V { x: f64 = 0; y: i32 = 0 }` | typed fields: while an instance keeps its class's layout, each a number of its kind in an inline slot; read and written unchecked where the program predicts a `V` (a variable declared `V`, `new V(...)`, `this`), behind one guard |
//! | `f64[]`, `i32[]` (on a variable, a field, a result) | a dense array: numbers of one kind, no holes; its elements read and written unchecked behind one guard |
//! | `f64(x)`, `i32(x)` | the gates: `+x` and `x \| 0`, the one place typed code converts a value |
//!
//! Measured (x64, Windows, December 2026, milliseconds; the repository's docs/benchmarks.md has
//! the benchmark suite and how to run it):
//!
//! | | untyped | typed, interpreted | typed, compiled (`dere`) | node (V8's JIT) |
//! |---|---|---|---|---|
//! | `mandelbrot`: doubles in nested loops | 152 | 84.2 | 14.8 | 13.5 |
//! | `intloop`: integer loops, an array by index | 115 | 113 | 25.1 | 13.7 |
//! | `particles`: 4000 particles of two `Vec3` fields (a class of `f64` fields), in place | 205 | 152 | 64.3 | 16.0 |
//! | `vecmath`: a `Vec3` class of `f64` fields, a new vector per operation | 209 | 167 | 128 | 16.9 |
//!
//! Integer loops gain little interpreted (an int32 pair is already one test: 115 to 113 ms)
//! and much compiled (25). On arm64 (Android), typed Mandelbrot runs in 175 ms interpreted and 42
//! compiled. Untyped code runs about as fast compiled as interpreted, so the JIT compiles only a
//! function whose code is at least a tenth typed instructions.
//!
//! **When a value does not match**, what happens depends on the place:
//!
//! - **A typed variable, parameter or result** is proven, never guarded: a flow the compiler cannot
//!   prove (a value read from an object, `JSON.parse`'s result, an untyped parameter) is a compile
//!   error at its place, which names the gate that fixes it. `i32` arithmetic that can overflow is
//!   an `f64` unless the program wraps it, `i32(a + b)`: never a silent wrap. A function with
//!   typed parameters is called directly by name; one used as a value (a method, an arrow, what the
//!   host calls) converts its typed parameters at its entry, as the gates do.
//! - **A class's typed fields and a dense array's elements** are predictions behind a guard: an
//!   object that is not the predicted kind takes the code as written, with the same result. Every
//!   store converts, from any code (`v.x = "2.5"` stores 2.5, an `i32` field takes 1.9 as 1, `push("3")`
//!   on an `f64[]` pushes 3), while the instance keeps its class's layout (a property added or
//!   deleted, a new prototype, `freeze` make it an ordinary object, as JS does); a typed field has
//!   an initialiser (`x: f64 = 0`). A write that would leave a hole in a dense array is a
//!   TypeError (`delete a[i]` a compile error), and `new Array(n)` there is n zeros.
//! - **The gates** never fail: `f64(x)` converts as `+x` does (a string parsed, an object's
//!   `valueOf` run, `undefined` NaN), `i32(x)` as `x | 0`.
//!
//! **In [`Context::eval`] and [`compile`]**, a source whose name ends in `.ts` is TypeScript: its
//! annotations are read and its locals inferred. `f64`, `i32` and the gates need no
//! declaration there. A project that type-checks with `tsc` declares them once, which the engine
//! accepts and ignores:
//!
//! ```ts
//! type f64 = number
//! type i32 = number
//! declare function f64(x: unknown): f64
//! declare function i32(x: unknown): i32
//! ```
//!
//! (A function *defined* under one of those names hides the gate in that program: a browser that
//! runs the same code gets `const f64 = (x) => +x` from a file only it loads.) A JavaScript source
//! has no annotations and infers nothing; its gates still convert.
//!
//! ```
//! use tsundere_vm::{Engine, Value};
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let engine = Engine::new()?;
//! let ctx = engine.context();
//! ctx.eval(
//!     r#"
//! class Body {
//!   x: f64 = 0; v: f64 = 0
//!   constructor(x = 0, v = 0) { this.x = x; this.v = v }   // stores convert: no types here
//! }
//!
//! function step(bodies: Body[], dt: f64): f64 {
//!   let energy: f64 = 0
//!   for (let i: i32 = 0; i < bodies.length; i++) {
//!     const b = bodies[i]           // predicted a Body: its fields are guarded reads and writes
//!     b.v -= b.x * dt               // a spring, on unboxed doubles
//!     b.x += b.v * dt
//!     const e = 0.5 * (b.v * b.v + b.x * b.x)   // inferred: an f64
//!     energy += e
//!   }
//!   return energy
//! }
//!
//! const bodies: Body[] = [new Body(1, 0), new Body(0, 1)]
//! // What the host calls: a function used as a value converts its typed parameters on entry.
//! globalThis.simulate = (steps: i32, dt: f64): f64 => {
//!   let energy: f64 = 0
//!   for (let i: i32 = 0; i < steps; i++) energy = step(bodies, dt)
//!   return energy
//! }
//! "#,
//!     "springs.ts",
//! )?;
//! let simulate = ctx.global().get(&ctx, "simulate")?;
//! let energy = simulate.call(&ctx, &Value::undefined(), &[1000.into(), 0.01.into()])?.as_number().unwrap();
//! assert!((energy - 1.0).abs() < 0.01, "{energy}"); // the springs keep their energy
//! // The entry converts what it is given, as `i32(x)` and `f64(x)` do.
//! let again = simulate.call(&ctx, &Value::undefined(), &[ctx.string("1000")?, 0.01.into()])?.as_number().unwrap();
//! assert!((again - 1.0).abs() < 0.01);
//!
//! // A value the compiler cannot prove a number is converted where it flows into a typed place,
//! // as the gate written there would convert it: a declared type is never an error.
//! ctx.eval("const n = JSON.parse('\"2\"');\nlet x: f64 = n;\nglobalThis.same = x === f64(n) && x === 2;", "flows.ts")?;
//! assert_eq!(ctx.global().get(&ctx, "same")?.as_bool(), Some(true));
//! # Ok(())
//! # }
//! ```
//!
//! **The JIT**: with the `dere` feature, [`Engine::new`] installs a Cranelift JIT that compiles each
//! function that is at least a tenth typed at a call (its first when it has a loop, else its
//! second; 0.5 to 15 ms a function); the rest runs interpreted, and compiled code leaves to the interpreter for what it
//! does not compile, with the same results. It runs on x86-64 (Windows, Linux) and arm64 (Android;
//! macOS); iOS never has it, and an Android app's process that is refused executable memory runs
//! every function interpreted. `TSUN_DERE=0` in the environment leaves it off at run time. Its
//! cost is Cranelift, in the build and in the binary (the repository's `tsun-dev`: 3.8 MB without
//! `dere`, 8.5 MB with it, on x64).
//!
//! # Features
//!
//! - `compiler` (default): [`compile`] and [`Context::eval`]. Without it (`default-features =
//!   false`) the library loads and runs bytecode files ([`Program::from_bytes`]) only, and links
//!   no parser (no SWC: 44 crates in its tree instead of 123): what a device links when its
//!   programs are compiled elsewhere. This crate's `examples/run`, a clean release build (x64, 8
//!   jobs): 3.9 MB built in 49 to 67 s with the compiler, 1.9 MB in 18 to 19 s without (two
//!   runs).
//! - `bundler`: the `bundler` module, the entry for a bundler that hands over its syntax tree
//!   (SWC's) with the declared types it collected. Implies `compiler`.
//! - `dere`: the engine compiles the functions with typed code to machine code with Cranelift (the
//!   engine's JIT, the half of it that warms to the code it likes); `TSUN_DERE=0` in the
//!   environment leaves it off ("Declared types", above).
//! - `interop`: the `interop` module, the door between this API and the C API on one VM, for a
//!   host moving from the C API to this one module by module.
//!
//! # Left out
//!
//! What the C API has that a Rust host does not need here: values as raw words with counts by
//! hand (a [`Value`] counts itself), a pending exception to take (an operation returns its
//! [`Exception`]), a class's numbers (a [`Class`] is typed). A host moving from the C API to this
//! one has both on one VM through the `interop` feature.
//!
//! Not here yet: integration with Rust's `async` (the host runs the jobs, with
//! [`Context::run_jobs`]); weak references to JS objects; symbols made from Rust (a symbol JS
//! made is a key as any value); a constructor for a host class that JS can `new` (instances are
//! made by [`Class::wrap`], in a native function for JS); a build ([`Context::build`]) through the
//! C API (a C host makes values container by container). Of typed functions: a derive of
//! [`Struct`] (its impl is written by hand), conversions of the host's own parameter types (a
//! newtype is converted in the closure, or is a [`Struct`]), a [`List`] of structs or of lent
//! text, a `List` or a `Vec` as a [`Callback`]'s result, a read of a property by name while a
//! view is lent (a `get` may run a getter), and compiled code's call of the raw entry of a typed
//! function it reaches as a value (`api.set4(...)`: it calls the fast entry, with the arguments as
//! the VM holds them; a function a program imports from a bridge it calls unboxed: the
//! repository's docs/native-calls.md and docs/host-imports.md).

#![cfg_attr(docsrs, feature(doc_cfg))]
// A typed function's closure is bound by the form of its arguments as a tuple (`Fn<Args>`), with
// its result's type left open: what `Fn(A) -> R` cannot say.
#![feature(unboxed_closures, fn_traits)]
#![warn(missing_docs)]

mod bridge;
mod build;
mod callback;
mod class;
mod engine;
mod error;
mod info;
#[cfg(feature = "interop")]
#[cfg_attr(docsrs, doc(cfg(feature = "interop")))]
pub mod interop;
pub mod limits;
mod lists;
mod program;
#[doc(hidden)]
pub mod shared;
mod shared_engine;
mod structs;
mod typed;
mod value;

pub use bridge::{Bridge, BridgeNeed, Import, ImportSig, Imports, LinkError, LinkProblem, ProblemKind};
pub use build::{BuildError, BuildFailed, Builder};
pub use callback::{CallArgs, CallError, Callback};
pub use class::Class;
pub use engine::{Context, ContextId, Engine, Handover, Persistent};
pub use error::{Error, ErrorKind, Exception};
pub use info::{Dispatch, Info, Jit, info};
pub use lists::{List, ListItem};
pub use program::Program;
pub use structs::Struct;
pub use typed::{Elem, FromJs, FunctionOptions, IntoJs, IntoThrow, Make, Missing, Param, Rest, This, Throw, TypedFn, TypedMethod, make};
pub use value::{Key, Name, Type, TypedArrayKind, Value, Visit, WalkError};
/// A typed function's signature as the function carries it ([`Value::signature`]): the types of
/// its parameters and of its result, the arguments it requires, its flags, its raw entry.
#[doc(inline)]
pub use tsundere_core::host::{Signature, TypeDesc, TypeKind};

/// What [`host_type!`] expands to names: not part of the API.
#[doc(hidden)]
pub mod __private {
    pub use crate::typed::{Bad, Call, HOST, HostHold, NoRaw, host_hold};
}

/// Compiles a program to its bytecode file, verified: what a build writes
/// ([`Program::to_bytes`]) and an engine of this version runs ([`Context::run`]).
///
/// `code` is one script, TypeScript or JavaScript: a bundler has linked the program. `name` is
/// the file the bytecode file records as its source, which an error's `stack` reads
/// (`<name>:<line>:<column>`); a name that ends in `.ts` is parsed as TypeScript, any other as
/// JavaScript.
///
/// The line comments `code` starts with (a bundler's header) are the file's preamble, kept as text
/// ([`Program::preamble`]); positions count their lines, so they are the lines of `code`.
///
/// The file belongs to this version of the engine: it carries the format's version and a
/// fingerprint of the opcode table, and an engine with another refuses it.
///
/// Compiling takes the engine's process-wide runtime lock (see "Threads" in the crate's
/// documentation).
#[cfg(feature = "compiler")]
#[cfg_attr(docsrs, doc(cfg(feature = "compiler")))]
pub fn compile(code: &str, name: &str) -> Result<Program, Error<'static>> {
    shared_engine::with_runtime(|| {
        let bytes = shared::compile_file(code, name).map_err(Error::Compile)?;
        Program::verified(bytes)
    })
}

/// The bytecode file: what is in one, read without running it.
///
/// The layout belongs to one version of the engine (`tsundere-core`'s `bytecode` describes it).
/// What every version keeps in place is the start: the magic `\0tsu`, the format's
/// [`VERSION`](file::VERSION), the opcode table's fingerprint, then the preamble.
///
/// ```
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// let file = tsundere_vm::compile("// name: demo\n\nconsole.log(1);\n", "app.js")?.to_bytes();
/// assert!(tsundere_vm::file::is_bytecode(&file) && tsundere_vm::file::fits(&file));
/// assert_eq!(tsundere_vm::file::preamble(&file), Some("// name: demo\n\n"));
/// let stamped = tsundere_vm::file::with_preamble(&file, "// name: demo\n// built: today\n\n").unwrap();
/// tsundere_vm::file::verify(&stamped)?;
/// assert!(tsundere_vm::file::disassemble(&stamped)?.len() > 0);
/// # Ok(())
/// # }
/// ```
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

    /// Loads the file as [`Program::from_bytes`](crate::Program::from_bytes) does, which runs the
    /// bytecode verifier over it, and keeps nothing: `Ok` when this engine would run it.
    pub fn verify(bytes: &[u8]) -> Result<(), Error<'static>> {
        crate::shared_engine::with_runtime(|| crate::shared::read(bytes).map(drop)).map_err(Error::Load)
    }

    /// What a file of this version imports from its host ([`Imports`](crate::Imports)): read from
    /// the file's host section alone, with no engine and nothing verified, so a host knows which
    /// of its engines a program needs before it starts any. [`Error::Load`] for bytes that are no
    /// file of this version, or a malformed section.
    ///
    /// ```
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let src = "declare module \"host:gl\" { type Level = 2; function draw(id: u32): void; }\nimport { draw } from \"host:gl\";\ndraw(1);";
    /// let file = tsundere_vm::compile(src, "app.ts")?.to_bytes();
    /// let imports = tsundere_vm::file::imports(&file)?;
    /// assert_eq!((imports.bridges[0].name.as_str(), imports.bridges[0].level), ("gl", 2));
    /// assert_eq!(imports.functions[0].name, "draw");
    /// # Ok(())
    /// # }
    /// ```
    pub fn imports(bytes: &[u8]) -> Result<crate::Imports, Error<'static>> {
        crate::shared::imports(bytes).map_err(Error::Load)
    }

    /// The file's functions and their instructions as text (what `tsun-dev dis` prints), once it
    /// is loaded and verified. The listing is for a person and changes with the engine.
    pub fn disassemble(bytes: &[u8]) -> Result<String, Error<'static>> {
        crate::shared_engine::with_runtime(|| crate::shared::read(bytes).map(|m| tsundere_core::dis::module(&m))).map_err(Error::Load)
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
/// ) -> Result<Vec<u8>, tsundere_vm::Error<'static>> {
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

    use super::Error;
    use crate::shared::one_compile;

    pub use swc_common;
    pub use swc_ecma_ast;
    #[doc(inline)]
    pub use tsundere_compiler::{Checked, Hint, HostElem, HostFunction, HostImports, HostParam, HostSignature, HostType, Implied, NumType, RealNames, Signature, TableReport, Target, TargetKind, TypeTable, TypedArray};

    /// How [`bytecode_tree`] writes a file.
    #[derive(Clone, Debug)]
    pub struct Options {
        /// With the debug section: each function's positions in the program's source files and
        /// its real name, which an error's `stack` reads. Without it the file is smaller, and a
        /// stack names a function by its place in the file, `#<function>+<instruction>`, which the
        /// section the file was cut from decodes.
        pub debug: bool,
        /// What the bundler declares of the host's functions the program imports (`import {
        /// setPosition } from "host:gl"`, which the tree keeps): each one's signature and whether
        /// it is optional, and the least level of each bridge. An import not declared here is
        /// required and declares no signature. The repository's docs/host-imports.md.
        pub host: HostImports,
    }

    impl Default for Options {
        fn default() -> Options {
            Options { debug: true, host: HostImports::default() }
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
    /// the two files may differ. [`Program::from_bytes`](crate::Program::from_bytes) loads it.
    pub fn bytecode_tree(
        module: &swc_ecma_ast::Module,
        cm: &swc_common::sync::Lrc<swc_common::SourceMap>,
        names: &RealNames,
        types: &TypeTable,
        options: &Options,
    ) -> Result<(Vec<u8>, TableReport), Error<'static>> {
        crate::shared_engine::with_runtime(|| {
            let _one = one_compile();
            let globals = crate::shared::globals();
            tsundere_compiler::bytecode_tree(module, cm, &globals, names, types, &options.host, options.debug).map_err(Error::Compile)
        })
    }

    /// The errors of the declared types in one of a program's modules, as a bundler parsed it
    /// (TypeScript's syntax stripped, before linking): each `<file>:<line>:<column>: <what>` at its
    /// place in the source. `types` hold the module's declared types as [`bytecode_tree`]'s do, but
    /// strictly: by the rules the engine compiles typed code by, an error of them is the program's.
    /// `imports` are the typed functions the module imports, by their local names. A module the
    /// compiler cannot compile for another reason is checked up to that point. With the errors come
    /// the conversions the types imply where the module wrote none ([`Implied`]): the bundler writes
    /// each gate into the module before it links, so the tree it hands [`bytecode_tree`] has it.
    pub fn check(
        module: &swc_ecma_ast::Module,
        cm: &swc_common::sync::Lrc<swc_common::SourceMap>,
        types: &TypeTable,
        imports: &HashMap<String, Signature>,
    ) -> Checked {
        check_with(module, cm, types, imports, &HostImports::default())
    }

    /// [`check`] with what the bundler declares of the host's functions (`host`, as
    /// [`Options::host`]): a typed host function's result is typed in the module as in the file.
    pub fn check_with(
        module: &swc_ecma_ast::Module,
        cm: &swc_common::sync::Lrc<swc_common::SourceMap>,
        types: &TypeTable,
        imports: &HashMap<String, Signature>,
        host: &HostImports,
    ) -> Checked {
        crate::shared_engine::with_runtime(|| {
            let _one = one_compile();
            let globals = crate::shared::globals();
            tsundere_compiler::check(module, cm, &globals, types, imports, host)
        })
    }
}
