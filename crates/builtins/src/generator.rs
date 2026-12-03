//! The generator prototype: what every generator function's `prototype` inherits from. Its
//! methods continue the generator (`Cx::resume_generator`; the VM's `interp/generator.rs` has the
//! frame) and wrap what comes back as an iterator result, or, for a step of a `yield*` that
//! hands the inner iterator's result object on, return that object as it is. A generator is its
//! own iterator: the prototype inherits %IteratorPrototype%'s `[Symbol.iterator]`.
//!
//! %GeneratorFunction.prototype% (`FUNCTION_PROTOTYPE`), what generator functions inherit from,
//! has only its tag here: the realm links it with this prototype (`prototype` / `constructor`).

use tsundere_core::native::{Args, Cx, GenStep, Handle, ResumeMode, Table, Throw};

pub const PROTOTYPE: Table = Table {
    methods: &[("next", next, 1), ("return", return_, 1), ("throw", throw, 1)],
    strings: &[("@@toStringTag", "Generator")],
    ..Table::EMPTY
};

pub const FUNCTION_PROTOTYPE: Table = Table { strings: &[("@@toStringTag", "GeneratorFunction")], ..Table::EMPTY };

fn resume(cx: &mut Cx, this: &Handle, mode: ResumeMode, v: &Handle, method: &str) -> Result<Handle, Throw> {
    let Some(r) = cx.resume_generator(this, mode, v) else {
        return Err(cx.type_error(&format!("{method} method called on incompatible receiver {}", this.describe())));
    };
    Ok(match r? {
        (result, GenStep::Result) => result,
        (value, GenStep::Done) => cx.iter_result(value, true),
        (value, _) => cx.iter_result(value, false),
    })
}

/// `next(v)`: runs the generator to its next `yield`, which evaluates to `v`.
pub fn next(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    resume(cx, this, ResumeMode::Next, args.get(0), "next")
}

/// `return(v)`: the generator returns `v` where it stopped, running the `finally` blocks around
/// that `yield`.
pub fn return_(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    resume(cx, this, ResumeMode::Return, args.get(0), "return")
}

/// `throw(e)`: `e` is thrown where the generator stopped.
pub fn throw(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    resume(cx, this, ResumeMode::Throw, args.get(0), "throw")
}
