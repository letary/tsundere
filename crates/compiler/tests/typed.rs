//! The soundness rules of the declared types `f64` / `i32` (docs/language.md, "Declared types"):
//! flows the compiler must reject, and a few programs it must accept.

use std::sync::Mutex;

// The compiler interns names in the runtime's process-wide state, which is not thread-safe.
static LOCK: Mutex<()> = Mutex::new(());

fn compile(src: &str) -> Result<(), String> {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    tsundere_compiler::compile(src, "t.ts", &tsundere_builtins::REALM.global_names()).map(|_| ())
}

#[track_caller]
fn rejects(src: &str, msg: &str) {
    match compile(src) {
        Ok(()) => panic!("accepted:\n{src}"),
        Err(e) => assert!(e.contains(msg), "wrong error for:\n{src}\n{e}"),
    }
}

#[test]
fn rejects_unproven_flows() {
    // A dynamic value into a typed place.
    rejects("function f(x: unknown): f64 { return x; }", "dynamic: convert it with f64(x)");
    rejects("function f(x) { const y: f64 = x; }", "dynamic: convert it with f64(x)");
    // An argument is converted at the call, as a method's parameter is at its entry; a literal
    // of another kind is still a slip.
    rejects("function f(x: f64) {} f('2');", "dynamic: convert it with f64(x)");
    // f64 into i32.
    rejects("function f(x: f64) { const y: i32 = x; }", "convert it with i32(x)");
    // i32 arithmetic is f64 unless wrapped or a proven loop step.
    rejects("function f(a: i32, b: i32): i32 { return a + b; }", "write i32(a + b)");
    rejects("function f(a: i32) { let s: i32 = 0; s += a; }", "write `s = i32(s + x)`");
    rejects("function f(i: i32) { i++; }", "can overflow");
    rejects("function f(n: i32) { for (let i: i32 = 0; i < n; i++) { i = 0; } }", "can overflow");
    rejects("function f(n: f64) { for (let i: i32 = 0; i < n; i++) {} }", "can overflow");
    rejects("function f(n: i32) { let i: i32 = 0; while (i < n) { if (n > 1) i++; } }", "can overflow");
    // A typed function trusts its arguments: only a direct, complete call.
    rejects("function f(x: f64): f64 { return x; } const g = f;", "only be called directly");
    rejects("function f(x: f64): f64 { return x; } print(f);", "only be called directly");
    rejects("function f(x: f64): f64 { return x; } f = null;", "only be called directly");
    rejects("function f(x: f64): f64 { return x; } f();", "takes 1 arguments");
    rejects("function f(x: f64): f64 { if (x > 0) return x; }", "can reach its end");
    // A typed register is never read before its declaration.
    rejects("function f() { let x: f64; }", "needs an initialiser");
    rejects("function f() { const y: f64 = x; const x: f64 = 1; }", "used before its declaration");
}

#[test]
fn rejects_typed_targets_of_the_new_forms() {
    // Destructuring, loop heads, logical assignment and `var` never write a typed variable.
    rejects("function f(xs) { let x: f64 = 0; [x] = xs; }", "cannot be the target of a destructuring pattern");
    rejects("function f(o) { let n: i32 = 0; ({ n } = o); }", "cannot be the target of a destructuring pattern");
    rejects("function f(o) { let n: i32 = 0; ({ a: n = 1 } = o); }", "cannot be the target of a destructuring pattern");
    rejects("function f(xs) { let x: f64 = 0; for (x of xs) {} }", "of a loop head");
    rejects("function f(o) { let k: i32 = 0; for (k in o) {} }", "of a loop head");
    // The parser refuses an annotation on the head before the compiler sees it.
    rejects("function f(xs) { for (const x: f64 of xs) {} }", "cannot use a type annotation");
    rejects("function f() { let x: f64 = 0; x ||= 1; }", "cannot assign it");
    rejects("function f() { let x: i32 = 0; x ??= 1; }", "cannot assign it");
    rejects("function f() { let x: f64 = 1; x &&= 2; }", "cannot assign it");
    rejects("function f() { var v: f64 = 1; }", "a `var` cannot be f64 / i32");
    rejects("function f(n: i32): i32 { var n = 1.5; return n; }", "a `var` cannot write it");
    // A typed parameter has no default and is no pattern; a typed function's list is plain.
    rejects("function f(x: f64 = 1) {}", "cannot be f64 / i32");
    rejects("function f(...xs: i32) {}", "cannot be f64 / i32");
    rejects("function f({ a }: f64) {}", "a destructuring pattern cannot be f64 / i32");
    rejects("function f(x: f64, y = 1): f64 { return x; }", "takes plain parameters only");
    rejects("function f(x: f64): f64 { return x; } f(...[1]);", "without a spread");
    // A pattern assignment in a loop is a write to every name: the counter step is unproven.
    rejects("function f(n: i32) { let t = 0; for (let i: i32 = 0; i < n; i++) { [t] = [i]; } }", "can overflow");
    rejects("function f(n: i32, xs) { for (let i: i32 = 0; i < n; i++) { for (i of xs) {} } }", "loop head");
    // do..while runs its body before the test: no counter proof there.
    rejects("function f(n: i32) { let i: i32 = 0; do { i++; } while (i < n); }", "can overflow");
    // A comma expression's parts are statements: two steps are two writes; a block that binds
    // another name writes the counter, as does a step that runs under a condition.
    rejects("function f(n: i32) { let i: i32 = 0; while (i < n) { i++, i++; } }", "can overflow");
    rejects("function f(n: i32) { for (let i: i32 = 0; i < n; i++) { { let j = 0; i++; } } }", "can overflow");
    rejects("function f(n: i32) { let i: i32 = 0; while (i < n) { n > 1 && (i++, n); } }", "can overflow");
    // `?:` and a comma expression: a branch, or the last part, of another type.
    rejects("function f(c: i32, a: f64, b: unknown): f64 { return c > 0 ? a : b; }", "dynamic: convert it with f64(x)");
    rejects("function f(c: i32, a: f64): i32 { return c > 0 ? c : a; }", "convert it with i32(x)");
    rejects("function f(c: i32): i32 { return (c, 1.5); }", "not an int32");
    rejects("function f(c: i32, o): f64 { return (c, o.x); }", "dynamic: convert it with f64(x)");
    rejects("function f(c: i32, a: f64): f64 { return c && a; }", "dynamic: convert it with f64(x)");
}

#[test]
fn accepts_typed_programs() {
    for src in [
        include_str!("../../../bench/typed/mandelbrot.ts"),
        include_str!("../../../bench/typed/intloop.ts"),
        // Gates, widening, the wrapping forms, literals adapting.
        "function f(x: number, a: i32): f64 { const d: f64 = a; return f64(x) * 0.5 + d + i32(x) + 1; }
         function g(a: i32, b: i32): i32 { return i32(i32(a * b) - 7) ^ (a >> 2) & 0xffffffff; }",
        // A counter that counts down, and a captured typed local (its cell starts at 0.0).
        "function f(n: i32): f64 {
           let x: f64 = 1;
           const twice = () => { x = x * 2; };
           for (let i: i32 = n; i > 0; i--) twice();
           return x;
         }",
        // What a minifier makes of loops: an inner counter (or a function's local) named as the
        // outer one, the step a part of a comma expression, in the body or in the update.
        "function f(n: i32): i32 {
           let s: i32 = 0;
           for (let i: i32 = 0; i < n; i++) {
             for (let i: i32 = 0; i < n; i++) s = i32(s + i);
             { const i = 5; s = i32(s + i); }
             const g = () => { let i = 0; i++; return i; };
             s = i32(s + i32(g()));
           }
           return s;
         }
         function g(n: i32): f64 {
           let x: f64 = 0;
           let i: i32 = 0;
           while (i < n) { x = x + 1, i++; }
           return x;
         }
         function h(n: i32): i32 {
           let j: i32 = 0;
           for (let i: i32 = 0; i < n; j = i32(j + 2), i++) {}
           return j;
         }",
        // `?:` branch by branch, and as an operand when both branches are typed; a comma
        // expression's last part.
        // A bitwise operator converts an f64 as JS does; a function called as a value checks its
        // typed parameters at its entry.
        "function f(x: f64): i32 { return x | 0; }
         function g(c: i32, a: f64): f64 { const y: f64 = (c > 0 ? a : 1) | 0; return y; }
         const h = (x: f64) => x;
         function o() { function p(x: i32): i32 { return x; } return p(2); }",
        "function clamp(x: f64, lo: f64, hi: f64): f64 { return x < lo ? lo : x > hi ? hi : x; }
         function pick(c: i32, a: i32, b: f64): f64 { const y: f64 = (c > 0 ? a : b) * 2; return c > 1 ? y : 1; }
         function mix(n: i32): i32 { let h: i32 = n; return h = i32(h * 3), h ^ (h >> 2); }",
    ] {
        if let Err(e) = compile(src) {
            panic!("rejected:\n{src}\n{e}");
        }
    }
}
