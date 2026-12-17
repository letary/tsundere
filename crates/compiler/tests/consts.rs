//! A module's constant of a number read as the number (`src/compile/scope.rs`, "The temporal dead
//! zone"): where it is folded and where it must not be, seen in the instructions. The test net
//! checks the values (tests/cases/const-fold-*).

use std::collections::HashMap;
use std::sync::Mutex;

use swc_common::SourceMap;
use swc_common::sync::Lrc;

// The compiler interns names in the runtime's process-wide state, which is not thread-safe.
static LOCK: Mutex<()> = Mutex::new(());

/// The disassembly of the function `name` in the TypeScript module `src` (`<main>` the module's).
fn dis(src: &str, name: &str) -> String {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let m = tsundere_compiler::compile(src, "t.ts", &tsundere_builtins::REALM.global_names()).unwrap_or_else(|e| panic!("{e}"));
    let text = tsundere_core::dis::module(&m);
    let mut out = String::new();
    let mut on = false;
    for line in text.lines() {
        if line.starts_with("fn #") {
            on = line.split_whitespace().nth(2) == Some(name);
        }
        if on {
            out.push_str(line);
            out.push('\n');
        }
    }
    assert!(!out.is_empty(), "no function {name} in:\n{text}");
    out
}

/// How many instructions of the disassembly have the opcode `op`.
fn count(d: &str, op: &str) -> usize {
    d.lines().filter(|l| l.split_whitespace().nth(1) == Some(op)).count()
}

#[track_caller]
fn ops(src: &str, name: &str, has: &[&str], not: &[&str]) -> String {
    let d = dis(src, name);
    for op in has {
        assert!(count(&d, op) > 0, "no {op} in:\n{d}");
    }
    for op in not {
        assert_eq!(count(&d, op), 0, "{op} in:\n{d}");
    }
    d
}

const KINDS: &str = "const START = 2, CLICK = 3, MOVE = 5, END = 6, SCENE = 28;\n";

#[test]
fn a_switch_over_constants_compares_with_the_table() {
    // The event emitter's shape: each `case` one `JEqK`, the test before it one `JEqK` too.
    let src = format!(
        "{KINDS}let pulse = 0;
         const emit = (id: number, kind: number): number => {{
           if (kind !== MOVE) pulse++;
           switch (kind) {{ case START: return 1; case CLICK: return 2; case MOVE: return 3; case END: return 4; case SCENE: return 5; }}
           return 0;
         }};
         print(emit(1, START));"
    );
    let d = ops(&src, "emit", &["JEqK"], &["JEq"]);
    assert_eq!(count(&d, "JEqK"), 6, "{d}");
    // The slots are read nowhere in it; the module's code still writes them.
    assert!(!d.contains("slot:START") && !d.contains("slot:MOVE"), "{d}");
    let main = dis(&src, "<main>");
    assert!(main.contains("SetMod") && main.contains("slot:SCENE"), "{main}");
}

#[test]
fn constants_fold_where_a_literal_has_a_better_form() {
    let src = "const A = 2, B = 6, Z = 0, H = 0.5;
       function f(x: number, a: number[]) { return [x + A, x * B, x << A, x & B, x | Z, a[A], x < B, x === H, A ? 1 : 0]; }
       print(f(1, [1, 2, 3]));";
    // `x + 2` the immediate form, `x * 6` against the table, the shift by a literal, the index
    // in the instruction, the test decided when compiled.
    let d = ops(src, "f", &["AddI", "MulK", "GetElemI", "JNLtK", "JNeK"], &["GetMod", "JmpIfNot"]);
    assert!(!d.contains("slot:"), "{d}");
    // Typed code: an `i32` and its constant are int32 arithmetic, the loop's bound a constant.
    let src = "const N = 100, W = 7;
       function g(n: i32): i32 { let s: i32 = 0; for (let i: i32 = 0; i < N; i++) s = i32(s + i * W); return s; }
       print(g(1));";
    ops(src, "g", &["JLtKW", "AddIW"], &["GetMod", "JLtW"]);
}

#[test]
fn an_f64_constant_stays_a_double() {
    // `D` declared `f64` is 4 as a double: its arithmetic is in doubles against the table, nothing
    // converted when it runs; its plain read loads the double.
    let src = "const D: f64 = 4, I: i32 = 3;
       function f(x: f64, i: i32): f64 { const y = i * D; return x * D + y; }
       function g(): number { return D; }
       function h(x: f64): f64 { return x + I; }
       print(f(1, 2), g(), h(1));";
    ops(src, "f", &["MulKF"], &["GetMod", "ToF64"]);
    let g = ops(src, "g", &["LoadK"], &["GetMod", "LoadI"]);
    assert!(g.contains("4.0") || g.contains("(4)"), "{g}");
    // An `i32` constant in an `f64` place: the double made when compiled.
    ops(src, "h", &["AddKF"], &["GetMod", "WToF"]);
}

#[test]
fn a_constant_is_found_by_its_binding() {
    // A parameter, a local, a catch variable, a class, an inner function of its name: those are read.
    for (src, name) in [
        ("const A = 1234; function f(A: number) { return A === 3 ? A : 0 } print(f(3));", "f"),
        ("const A = 1234; function f() { const A = 3; let x = 0; x += A; return x } print(f());", "f"),
        ("const A = 1234; function f() { try { throw 3 } catch (A) { return A } } print(f());", "f"),
        ("const A = 1234; function f() { class A {} return A } print(f());", "f"),
        ("const A = 1234; function f() { function A() { return 3 } return A } print(f());", "f"),
        ("const A = 1234; function f() { for (let A = 0; A < 3; A++) {} return 0 } print(f());", "f"),
    ] {
        let d = dis(src, name);
        assert!(!d.contains("1234"), "{src}\n{d}");
    }
    // A `let` (written or not), a `var`: never folded.
    for src in [
        "let A = 1234; function f() { return A } print(f());",
        "var A = 1234; function f() { return A } print(f());",
        "let A = 1234; function f() { return A } A = 3; print(f());",
    ] {
        let d = dis(src, "f");
        assert!(d.contains("GetMod") && !d.contains("1234"), "{src}\n{d}");
    }
}

#[test]
fn a_function_that_can_run_first_reads_the_slot() {
    // A call before the declaration: the function may run before the slot is written, so it reads
    // the slot (its zero, as it always did); the module's code after the declaration folds.
    let src = "function f() { return A } print(f()); const A = 1234; print(A, f());";
    assert!(dis(src, "f").contains("GetMod"));
    let main = dis(src, "<main>");
    assert!(main.contains("1234") && main.contains("SetMod"), "{main}");
    // The module's own code before the declaration: in its dead zone, a throw.
    let src = "function f() { return 0 } const x = A; const A = 1234; print(x, f());";
    let main = dis(src, "<main>");
    assert!(main.contains("ReferenceError") || main.contains("ThrowRef") || main.contains("Throw"), "{main}");
    // Only inert statements before it: folded in every function, also in one declared first, a
    // class's method, an arrow.
    let src = "\"use strict\"; type T = number; declare const host: number;
       function f() { return A } class C { static s = 1; m() { return A } } const g = () => A;
       const A = 1234; print(f(), new C().m(), g());";
    for name in ["f", "m", "g"] {
        let d = dis(src, name);
        assert!(!d.contains("GetMod"), "{name}\n{d}");
    }
    // A class whose static initialiser reads a name runs code when it is defined (it could read
    // the constant): not inert.
    let src = "class C { static s = typeof f } function f() { return A } const A = 1234; print(C.s, f());";
    assert!(dis(src, "f").contains("GetMod"));
    // A declaration list: an earlier initialiser that calls runs first.
    let src = "function f() { return B } const A = f(), B = 1234; print(A, f());";
    assert!(dis(src, "f").contains("GetMod"));
    let src = "function f() { return B } const A = 1, B = 1234, C = f(); print(A, C);";
    assert!(!dis(src, "f").contains("GetMod"));
}

#[test]
fn an_exported_constant_checks() {
    // The check of a module (a bundler's) compiles its exports: an exported constant folded in a
    // function and a `switch` is no type error.
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let cm: Lrc<SourceMap> = Default::default();
    let src = "export const START = 2, MOVE = 5;
       export function kind(k: i32): i32 { switch (k) { case START: return MOVE; case MOVE: return START; } return k === MOVE ? 1 : 0; }";
    let m = tsundere_compiler::parse(&cm, src, "/app.ts").unwrap_or_else(|e| panic!("{e}"));
    let c = tsundere_compiler::check(&m, &cm, &tsundere_builtins::REALM.global_names(), &Default::default(), &HashMap::new(), &Default::default());
    assert_eq!(c.errors, Vec::<String>::new());
}

#[test]
fn a_typed_switch_compares_unchecked() {
    // An `i32` discriminant against int32 cases: `JEqKW` / `JEqW`; another number the generic test.
    let src = format!(
        "{KINDS}const HALF = 0.5;
         function f(k: i32, j: i32): i32 {{ switch (k) {{ case START: return 1; case j: return 2; case HALF: return 3; case MOVE: return 4; }} return 0; }}
         print(f(2, 3));"
    );
    let d = ops(&src, "f", &["JEqKW", "JEqW", "JEqK"], &["JEq", "Move"]);
    assert_eq!(count(&d, "JEqKW"), 2, "{d}");
    // An `f64` against numbers: `JEqKF`, an `i32` case widened.
    let src = "const D: f64 = 2, I = 3;
       function f(x: f64, i: i32): i32 { switch (x) { case D: return 1; case I: return 2; case 0.5: return 3; case i: return 4; } return 0; }
       print(f(2, 3));";
    let d = ops(src, "f", &["JEqKF", "WToF", "JEqF"], &["JEqK", "JEq", "Move"]);
    assert_eq!(count(&d, "JEqKF"), 3, "{d}");
    // A case expression that can assign the discriminant's variable: the switch compares a copy.
    let src = "function f(k: i32): i32 { switch (k) { case (k = 2): return 1; case 3: return 2; } return k; } print(f(2));";
    let d = dis(src, "f");
    assert_eq!(d.lines().nth(1).and_then(|l| l.split_whitespace().nth(1)), Some("Move"), "{d}");
    // A dynamic discriminant: the generic tests, no copy of a parameter no case assigns.
    let src = format!("{KINDS}function f(k: any) {{ switch (k) {{ case START: return 1; case \"s\": return 2; }} return 0; }} print(f(2));");
    ops(&src, "f", &["JEqK"], &["JEqKW", "Move"]);
}
