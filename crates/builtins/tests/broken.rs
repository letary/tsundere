//! A panic of the engine's own code that leaves an interpreter run (here a builtin's `expect` of a
//! prototype its realm left out, the kind of bug an internal error is) breaks the engine: the
//! panic reaches the host's call, every later entry panics instead of running on what the run
//! left behind, and dropping the VM frees nothing. A test binary of its own: the broken state is
//! the process's.

use tsundere_core::Vm;
use tsundere_core::native::{Global, Intrinsic, Realm, Table};

/// No iterator prototypes: `[].values()` panics inside the builtin (`Cx::new_object_from`).
static REALM: Realm = Realm {
    globals: &[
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

fn compile(src: &str) -> tsundere_core::Module {
    tsundere_compiler::compile(src, "t.js", &REALM.global_names()).unwrap()
}

fn message(p: &(dyn std::any::Any + Send)) -> String {
    p.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| p.downcast_ref::<String>().cloned()).unwrap_or_default()
}

#[test]
fn a_panic_out_of_a_run_breaks_the_engine() {
    let mut vm = Vm::new(&REALM);
    assert_eq!(vm.run_module(compile("let a = 1 + 1;")), Ok(()));
    assert!(!tsundere_core::vm::is_broken());
    // The panic leaves JS frames (`f` five deep, a `finally`) behind it.
    let deep = compile("function f(n) { if (n == 0) { return [1].values(); } return f(n - 1); } try { f(5); } finally { }");
    let p = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| vm.run_module(deep))).expect_err("the panic reaches the host");
    assert_eq!(message(&*p), "the realm has no ArrayIteratorPrototype");
    assert!(tsundere_core::vm::is_broken());
    // Nothing runs on the broken VM.
    let p = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| vm.run_module(compile("let b = 2;")))).expect_err("refused");
    assert!(message(&*p).starts_with("the engine was left broken by an internal error"), "{}", message(&*p));
    let p = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| vm.collect())).expect_err("refused");
    assert!(message(&*p).starts_with("the engine was left broken"));
    // Dropped, it frees nothing (its heap is not walked), and no other VM is made over its state.
    drop(vm);
    assert!(Vm::try_new(&REALM).is_none());
}
