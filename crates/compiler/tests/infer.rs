//! Inference (ARCHITECTURE.md, "Inference"): which locals the compiler types without a declaration,
//! seen in the instructions it makes. The test net checks that what they compute is the untyped
//! text's; these check that the typed forms are there (and are not where a use forbids them).

use std::sync::Mutex;

// The compiler interns names in the runtime's process-wide state, which is not thread-safe.
static LOCK: Mutex<()> = Mutex::new(());

/// The disassembly of the function `name` in the TypeScript module `src`.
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

/// The opcodes a disassembly has, by name.
fn has(d: &str, op: &str) -> bool {
    d.lines().any(|l| l.split_whitespace().nth(1) == Some(op))
}

#[track_caller]
fn typed(src: &str, name: &str, ops: &[&str], not: &[&str]) {
    let d = dis(src, name);
    for op in ops {
        assert!(has(&d, op), "no {op} in:\n{d}");
    }
    for op in not {
        assert!(!has(&d, op), "{op} in:\n{d}");
    }
}

const STRUCT: &str = "class P implements Struct { x: f64; y: f64; constructor(x: number, y: number) { this.x = x; this.y = y } }\n";

#[test]
fn a_tree_of_field_reads_types_its_local() {
    // `dx` is typed: the arithmetic on it is unchecked, its reads convert on a miss (stubs).
    let src = format!("{STRUCT}function f(a: P, b: P) {{ const dx = a.x - b.x; const dy = a.y - b.y; return dx * dx + dy * dy }}");
    typed(&src, "f", &["GetFieldF", "SubF", "MulF", "AddF", "ToF64"], &["Sub", "Mul", "Add"]);
}

#[test]
fn a_lone_read_is_typed_only_where_every_use_is_arithmetic() {
    typed("function f(a: f64[], i: number) { const x = a[i]; return x * 2 + 1 }", "f", &["GetNumF", "MulKF"], &["GetElem"]);
    typed("function f(a: f64[], i: number) { const x = a[i]; return x === undefined ? 0 : x }", "f", &["GetElem"], &["GetNumF"]);
    typed("function f(a: f64[], i: number) { const x = a[i]; return x ?? 0 }", "f", &["GetElem"], &["GetNumF"]);
    typed("function f(a: f64[], i: number, out: number[]) { const x = a[i]; out.push(x) }", "f", &["GetElem"], &["GetNumF"]);
    typed("function f(a: f64[], i: number) { const x = a[i]; return `${x}` }", "f", &["GetElem"], &["GetNumF"]);
    // A struct's field and a dense element may belong to a plain object: no safe place.
    typed(&format!("{STRUCT}function f(a: f64[], i: number, p: P) {{ const x = a[i]; p.x = x }}"), "f", &["GetElem"], &["GetNumF"]);
    // A tree's value is the text's for every number and undefined: any use.
    typed("function f(a: f64[], i: number, out: number[]) { const x = a[i] * 2; out.push(x) }", "f", &["GetNumF", "MulKF"], &[]);
}

#[test]
fn literals_steps_and_calls() {
    typed("function f(n: number) { let s = 0; const k = 0.5; for (let i = 0; i < 10; i++) s += k * i; return s }", "f", &["AddF", "MulF", "AddIW"], &[]);
    typed("function f(y: number) { const r = Math.sqrt(2); return r * 3 }", "f", &["ToF64", "MulKF"], &[]);
    // A step no loop proves keeps an integer counter dynamic, an accumulator of doubles typed.
    typed("function f(n: number) { let c = 0; while (c < n) c++; return c }", "f", &[], &["AddIW", "AddKF"]);
    // Integer arithmetic with no bound is never a wrap: the generic instructions (an int32 while it
    // fits); arithmetic that is not integer is a double.
    typed("function f(s: string) { let h = 0; for (let i = 0; i < s.length; i++) h = h * 31 + (s.charCodeAt(i) | 0); return h }", "f", &["MulK", "Add"], &["MulWrap", "AddWrap", "MulKF"]);
    typed("function f(s: string) { let h = 0.5; for (let i = 0; i < s.length; i++) h = h * 31 + (s.charCodeAt(i) | 0); return h }", "f", &["MulKF", "AddF"], &["MulWrap"]);
}

#[test]
fn counters_and_their_ranges() {
    // A length bound (compared as int32s), a step of 4, index arithmetic proved within int32.
    typed("function f(a: Uint8Array) { let s = 0; for (let p = 0; p < a.length; p += 4) s += a[p + 1]; return s }", "f", &["AddIW", "GetLenW", "JLtW", "GetNumF", "AddF"], &["Add", "GetElem"]);
    typed("function f() { let t = 0.5; for (let i = 0; i < 16; i++) t += i * 4 + 1; return t }", "f", &["MulWrap", "AddIW", "AddF"], &["Mul", "Add"]);
    // Counting down from a length.
    typed("function f(a: f64[]) { let s = 0; for (let i = a.length - 1; i >= 0; i--) s += a[i]; return s }", "f", &["SubIW", "GetLenW"], &["Sub"]);
    // Index arithmetic no range keeps in int32: generic, an int32 key while it fits.
    typed("function f(a: Uint8Array, w: i32, h: i32) { let s = 0; for (let y = 1; y < h - 1; y++) { const o = (y * w + 1) * 4; s += a[o - w * 4] + a[o]; } return s }", "f", &["Mul", "GetNumF", "AddF"], &["MulKF", "MulF", "GetElem"]);
    // `<=` an int32 that may be 2^31 - 1, a step of 8 under one that may be 2^31 - 2: not proved.
    typed("function f(n: i32) { let c = 0; for (let i = 0; i <= n; i += 4) c += 1; return c }", "f", &[], &["AddIW"]);
    typed("function f(n: i32) { let c = 0; for (let i = 0; i < n; i += 8) c += 1; return c }", "f", &[], &["AddIW"]);
    // A product that may be -0 is no int32.
    typed("function f(k: i32) { let t = 0; for (let i = -3; i < 3; i++) t += i * 0; return t }", "f", &[], &["MulWrap"]);
}

#[test]
fn functions_called_as_values_gate_their_parameters() {
    let src = format!("{STRUCT}class Q {{ scale(k: f64): f64 {{ return k * 2 }} }}\nconst g = (a: i32) => a | 1;");
    typed(&src, "scale", &["ToF64", "MulKF"], &[]);
    typed(&src, "g", &["ToI32", "BitOrW"], &[]);
}
