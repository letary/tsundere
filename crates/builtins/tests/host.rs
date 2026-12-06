//! The VM as an embedder uses it, and the native contract as a builtin outside the VM crate uses
//! it: two modules on one VM, one VM at a time, compiling on several threads, a realm with
//! natives of its own that use the `Cx` operations no shipped builtin uses yet.

use tsundere_core::Vm;
use tsundere_core::native::{Args, Cx, ErrorKind, Global, Handle, Intrinsic, Name, Realm, Table, Throw};
use std::cell::RefCell;

thread_local! {
    /// What the test natives saw, in order.
    static SEEN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn seen() -> Vec<String> {
    SEEN.with(|s| core::mem::take(&mut *s.borrow_mut()))
}

/// `record(...values)`: ToString of each, kept for the test to read.
fn record(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    for a in args.iter() {
        let text = cx.to_rust_string(a)?;
        SEEN.with(|s| s.borrow_mut().push(text));
    }
    Ok(Handle::undefined())
}

/// `same(a, b)`: "SameValue SameValueZero ===" as three digits.
fn same(_cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let (a, b) = (args.get(0), args.get(1));
    let n = (a.same_value(b) as i32) * 100 + (a.same_value_zero(b) as i32) * 10 + a.strict_equals(b) as i32;
    Ok(Handle::int(n))
}

/// `setAt(o, i, v)`: `o[i] = v` through `Cx::set_index`; returns `o`.
fn set_at(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let i = cx.to_length(args.get(1))?;
    cx.set_index(args.get(0), i, args.get(2))?;
    Ok(args.get(0).clone())
}

/// `swapXY(o)`: swaps `o.x` and `o.y`, naming `x` by text and `y` by an interned `Name`.
fn swap_xy(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = args.get(0);
    let y = cx.name("y");
    let a = cx.get(o, "x")?;
    let b = cx.get(o, y)?;
    cx.set(o, "x", &b)?;
    cx.set(o, y, &a)?;
    Ok(cx.get(o, Name::LENGTH)?)
}

/// `rangeError(m)`: a RangeError made, not thrown.
fn range_error(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let m = cx.to_rust_string(args.get(0))?;
    cx.new_error(ErrorKind::Range, &m)
}

static TEST_REALM: Realm = Realm {
    globals: &[
        Global::Function("record", record, 0),
        Global::Function("same", same, 2),
        Global::Function("setAt", set_at, 3),
        Global::Function("swapXY", swap_xy, 1),
        Global::Function("rangeError", range_error, 1),
        Global::Object("Math", &tsundere_builtins::math::MATH),
        Global::Class(&tsundere_builtins::error::ERROR),
        Global::Class(&tsundere_builtins::error::TYPE_ERROR),
        Global::Class(&tsundere_builtins::error::RANGE_ERROR),
        Global::Class(&tsundere_builtins::error::REFERENCE_ERROR),
        Global::Class(&tsundere_builtins::error::SYNTAX_ERROR),
    ],
    prototypes: &[
        (Intrinsic::ArrayPrototype, &tsundere_builtins::array::PROTOTYPE),
        (Intrinsic::StringPrototype, &tsundere_builtins::string::PROTOTYPE),
        (Intrinsic::NumberPrototype, &Table::EMPTY),
        (Intrinsic::BooleanPrototype, &Table::EMPTY),
    ],
    async_start: None,
    async_generator_start: None,
    async_from_sync: None,
    math: &[],
};

fn compile(realm: &Realm, src: &str) -> tsundere_core::Module {
    tsundere_compiler::compile(src, "t.js", &realm.global_names()).unwrap()
}

#[test]
fn natives_of_an_embedder() {
    let mut vm = Vm::new(&TEST_REALM);
    let m = compile(
        &TEST_REALM,
        "record(same(0 / 0, 0 / 0), same(0, -0), same(1, 1.0), same('a', 'a'), same({}, {}));
         const a = [1, 2];
         record(setAt(a, 0, 'z').join(), setAt(a, 2, 'w').join());
         const o = { x: 1, y: 2 };
         record(swapXY(o), o.x, o.y);
         const e = rangeError('far');
         record(e instanceof RangeError, e.message, '' + e);
         try { setAt(null, 0, 1); } catch (err) { record(err.name); }",
    );
    assert_eq!(vm.run_module(m), Ok(()));
    assert_eq!(
        seen(),
        ["110", "11", "111", "111", "0", "z,2", "z,2,w", "undefined", "2", "1", "true", "far", "RangeError: far", "TypeError"]
    );
}

#[test]
fn modules_share_the_prototypes_and_stay_loaded() {
    let mut vm = Vm::new(&TEST_REALM);
    // The first module leaves a closure on a prototype every module shares; it reads its own
    // module's slots (`suffix`), which the second module does not have.
    let m1 = compile(
        &TEST_REALM,
        "const suffix = '!'; let calls = 0;
         Error.prototype.hello = function () { calls = calls + 1; return this.message + suffix + calls; };",
    );
    let m2 = compile(&TEST_REALM, "record(new Error('a').hello(), new TypeError('b').hello());");
    assert_eq!(vm.run_module(m1), Ok(()));
    assert_eq!(vm.run_module(m2), Ok(()));
    assert_eq!(seen(), ["a!1", "b!2"]);
    let m3 = compile(&TEST_REALM, "null.x;");
    assert_eq!(vm.run_module(m3), Err("TypeError: Cannot read properties of null (reading 'x')".to_string()));
}

#[test]
#[should_panic(expected = "a VM exists already")]
fn one_vm_at_a_time() {
    let _a = Vm::new(&TEST_REALM);
    let _b = Vm::new(&TEST_REALM);
}

/// A module compiled for another realm's globals is refused with the reason when it is loaded
/// (`realm::check_globals`), an ordinary error: nothing of it runs.
#[test]
fn a_module_for_another_realm() {
    let mut vm = Vm::new(&TEST_REALM);
    let m = compile(&tsundere_builtins::REALM, "print(1);");
    let e = vm.run_module(m).expect_err("refused");
    assert!(e.contains("compiled for other globals"), "{e}");
}

#[test]
fn compiling_on_several_threads() {
    // The runtime state is process-wide; the compiler's entry points take its lock, so the
    // threads take turns instead of racing (and wait while a test's VM holds it).
    let threads: Vec<_> = (0..8)
        .map(|t| {
            std::thread::spawn(move || {
                for i in 0..50 {
                    let src = format!("const o = {{ a{t}_{i}: 'x{i}', 1: {i} }}; record(o.a{t}_{i}, `t{t}`);");
                    compile(&TEST_REALM, &src);
                }
            })
        })
        .collect();
    for t in threads {
        t.join().unwrap();
    }
    let mut vm = Vm::new(&TEST_REALM);
    assert_eq!(vm.run_module(compile(&TEST_REALM, "record(1 + 1);")), Ok(()));
    assert_eq!(seen(), ["2"]);
}

/// A realm without promises (`async_start` and `async_generator_start` left out): an async
/// function's call is a TypeError the program can catch, at the call, and the VM runs on.
#[test]
fn async_functions_in_a_realm_without_promises() {
    let mut vm = Vm::new(&TEST_REALM);
    let m = compile(
        &TEST_REALM,
        "async function f() { return 1; }
         async function* g() { yield 1; }
         try { f(); } catch (e) { record(e.name, e.message); }
         try { g(); } catch (e) { record(e.name); }
         record('after');",
    );
    assert_eq!(vm.run_module(m), Ok(()));
    assert_eq!(seen(), ["TypeError", "an async function in a realm without promises is not supported by this engine", "TypeError", "after"]);
    assert_eq!(vm.run_module(compile(&TEST_REALM, "record(1 + 1);")), Ok(()));
    assert_eq!(seen(), ["2"]);
}

/// A realm with async functions but no CreateAsyncFromSyncIterator (`async_from_sync` left out):
/// `for await` over a sync iterable is a TypeError where it starts, which the async function
/// catches; one over an async iterable runs.
#[test]
fn for_await_in_a_realm_without_async_from_sync() {
    let r = &tsundere_builtins::REALM;
    let realm: &'static Realm = Box::leak(Box::new(Realm {
        globals: r.globals,
        prototypes: r.prototypes,
        async_start: r.async_start,
        async_generator_start: r.async_generator_start,
        async_from_sync: None,
    math: &[],
    }));
    let mut vm = Vm::new(realm);
    let m = compile(
        realm,
        "globalThis.seen = [];
         async function f() {
           try { for await (const x of [1, 2]) seen.push(x); } catch (e) { seen.push(e.name + ': ' + e.message); }
           const it = { [Symbol.asyncIterator]() { let n = 0; return { next: () => Promise.resolve({ value: n, done: n++ > 0 }) }; } };
           for await (const x of it) seen.push('async ' + x);
         }
         f();",
    );
    assert_eq!(vm.run_module(m), Ok(()));
    assert_eq!(vm.run_jobs(), Ok(()));
    // What the program saw, as the text of an error a second module throws.
    let read = compile(realm, "throw new Error(globalThis.seen.join('; '));");
    assert_eq!(
        vm.run_module(read),
        Err("Error: TypeError: `for await` over a sync iterable in a realm without promises is not supported by this engine; async 0".to_string())
    );
}
