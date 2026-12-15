//! Inference (docs/language.md, "Inference"): which locals the compiler types without a declaration,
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

const TYPED: &str = "class P { x: f64 = 0; y: f64 = 0; constructor(x: number, y: number) { this.x = x; this.y = y } }\n";

#[test]
fn a_tree_of_field_reads_types_its_local() {
    // `dx` is typed: the arithmetic on it is unchecked, its reads convert on a miss (each one
    // instruction, `GetFieldNF`).
    let src = format!("{TYPED}function f(a: P, b: P) {{ const dx = a.x - b.x; const dy = a.y - b.y; return dx * dx + dy * dy }}");
    typed(&src, "f", &["GetFieldNF", "SubF", "MulF", "AddF"], &["Sub", "Mul", "Add", "ToF64"]);
}

#[test]
fn a_lone_read_is_typed_only_where_every_use_is_arithmetic() {
    typed("function f(a: f64[], i: number) { const x = a[i]; return x * 2 + 1 }", "f", &["GetNumF", "MulKF"], &["GetElem"]);
    typed("function f(a: f64[], i: number) { const x = a[i]; return x === undefined ? 0 : x }", "f", &["GetElem"], &["GetNumF"]);
    typed("function f(a: f64[], i: number) { const x = a[i]; return x ?? 0 }", "f", &["GetElem"], &["GetNumF"]);
    typed("function f(a: f64[], i: number, out: number[]) { const x = a[i]; out.push(x) }", "f", &["GetElem"], &["GetNumF"]);
    typed("function f(a: f64[], i: number) { const x = a[i]; return `${x}` }", "f", &["GetElem"], &["GetNumF"]);
    // A typed field and a dense element may belong to a plain object: no safe place.
    typed(&format!("{TYPED}function f(a: f64[], i: number, p: P) {{ const x = a[i]; p.x = x }}"), "f", &["GetElem"], &["GetNumF"]);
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
    // A string: its `length` an int32, `charCodeAt` a number, so the hash is typed arithmetic.
    typed("function f(s: string) { let h = 0; for (let i = 0; i < s.length; i++) h = (h * 31 + s.charCodeAt(i)) | 0; return h }", "f", &["GetLenW", "JLtW", "StrCodeAt", "ToF64", "AddF"], &["Add", "JLt"]);
    // An array of anything, a tuple: only its `length` is read by the declaration (an int32).
    typed("function f(a: unknown[]) { let n = 0; for (let i = 0; i < a.length; i++) if (a[i]) n++; return n }", "f", &["AddIW", "GetLenW", "JLtW"], &["JLt"]);
    typed("function f(a: readonly [string, number]) { const n = a.length; return n - 1 }", "f", &["GetLenW", "SubIW"], &["Sub"]);
    typed("function f(a: ArrayLike<number>) { let n = 0; for (let i = 0; i < a.length; i++) n++; return n }", "f", &["JLt"], &["GetLenW"]);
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
fn masked_integer_loops_avoid_conversion_chains() {
    let src = include_str!("../../../bench/intloop.js");
    typed(src, "mix", &["Shr", "BitXor", "AddWrap", "BitAndW"], &["ToI32", "WToF", "AddF"]);
    typed(src, "sumArray", &["GetElem", "BitAnd"], &["ToI32", "WToF"]);
    typed("function f(x) { const a = x | 0; return a }", "f", &["ToI32"], &[]);
    typed("function f(x: i32, y: i32) { return (x + y) & 255 }", "f", &["AddWrap", "BitAndW"], &["AddF", "WToF", "ToI32"]);
    typed("function f(x: f64, y: i32) { return (x + y) & 255 }", "f", &["AddF", "ToI32"], &["AddWrap"]);
}

#[test]
fn functions_called_as_values_gate_their_parameters() {
    let src = format!("{TYPED}class Q {{ scale(k: f64): f64 {{ return k * 2 }} }}\nconst g = (a: i32) => a | 1;");
    typed(&src, "scale", &["ToF64", "MulKF"], &[]);
    typed(&src, "g", &["ToI32", "BitOrW"], &[]);
}

#[test]
fn a_lone_field_read_is_one_instruction() {
    // `+p.x` in one instruction (`GetFieldNF`; an `i32` field in arithmetic `GetFieldNW`): no stub.
    let src = "class P { x: f64 = 0; n: i32 = 0; constructor(x: number, n: number) { this.x = x; this.n = n } }\nfunction f(a: P) { const x = a.x; return x * 2 + a.n }";
    typed(src, "f", &["GetFieldNF", "GetFieldNW", "MulKF"], &["GetFieldF", "GetFieldW", "GetProp", "ToF64"]);
    // An `i32` field read alone starts an `i32` local: the read as written, then `x | 0`; a loop
    // it bounds is a proved counter's.
    let src = "class P { n: i32 = 0 }\nfunction f(a: P) { const n = a.n; let s = 0; for (let i = 0; i < n; i++) s += i; return s }";
    typed(src, "f", &["ToI32", "AddIW", "JLtW"], &["GetFieldNW", "Incr", "JLt "]);
    // So does an element of a typed array of integers (`GetNumW`); a `Uint32Array`'s or a
    // `Float64Array`'s is a double.
    let src = "function f(a: Int32Array, b: Float64Array, c: Uint32Array) { const k = a[0]; const end = a[k]; let s = 0; for (let p = k; p < end; p++) s += b[p] + c[p]; return s }";
    typed(src, "f", &["GetNumWI", "GetNumW", "AddIW", "JLtW", "AddF"], &["GetElem", "Incr"]);
    // Compared with a number, or used as a key written, it stays an `i32`; tested against
    // `undefined` it is the read as written.
    let src = "function f(a: Int32Array, i: i32) { const j = a[i]; if (j === i) return 0; a[j] = 1; return j * 2 }";
    typed(src, "f", &["GetNumW"], &["GetElem"]);
    let src = "function f(a: Int32Array, i: i32) { const j = a[i]; if (j === undefined) return 0; return j * 2 }";
    typed(src, "f", &["GetElem"], &["GetNumW"]);
    // With a default, the read as written is a stub's.
    let src = format!("{TYPED}function f(a: P) {{ const x = a.x ?? 1; return x * 2 }}");
    typed(&src, "f", &["GetFieldF", "ToF64"], &["GetFieldNF"]);
}

#[test]
fn a_number_property_is_read_and_converted_by_one_instruction() {
    // A property declared `number` (a hint) in arithmetic: `GetPropN`, no read and gate apart.
    let src = "class B { x: number = 0; vx: number = 1; step(dt: number) { this.x = this.x + this.vx * dt } }";
    typed(src, "step", &["GetPropN", "MulF", "AddF", "ToF64"], &["GetProp", "Move", "Add", "Mul"]);
    let src = "interface C { g: number }
function f(v: number, c: C) { return v * c.g }";
    typed(src, "f", &["GetPropN", "ToF64", "MulF"], &["GetProp", "Move"]);
    // A property of no declared number stays the read as written.
    let src = "interface C { g: string }
function f(v: number, c: C) { return v * c.g }";
    typed(src, "f", &["GetProp"], &["GetPropN"]);
    // A parameter declared `number` that a converting tree reads is converted once, at the body's
    // start, where no use can tell; one read in generic arithmetic only is left as it is.
    let src = "class B { x: number = 0; v: number = 1; step(dt: number) { this.x = this.x + this.v * dt; this.v = this.v - dt * 2 } }";
    typed(src, "step", &["ToF64", "MulF", "MulKF"], &["Mul", "MulK"]);
    assert_eq!(dis(src, "step").matches("ToF64").count(), 1, "one conversion of the parameter");
    let src = "class B { x: number = 0; step(dt?: number) { return dt === undefined ? this.x : this.x * dt } }";
    assert_eq!(dis(src, "step").matches("ToF64").count(), 1, "tested against undefined: converted where it is read");
    let src = "function f(v: number, k: number) { return v * k + v / k - k }";
    typed(src, "f", &["Mul", "Div"], &["ToF64", "MulF"]);
    // A relational comparison of declared numbers compares doubles; an equality converts nothing.
    let src = "class U { x: number = 0; r: number = 1; near(o: U) { return o.x - this.x < this.r } }";
    typed(src, "near", &["GetPropN", "SubF"], &["GetProp", "JLt", "JNLt"]);
    // (Each read a declared field's, `GetFieldD`: a value, as written.)
    let src = "class U { hp: number = 0; same(o: U) { return this.hp === o.hp } }";
    typed(src, "same", &["GetFieldD"], &["GetPropN"]);
}

#[test]
fn a_math_call_is_one_instruction_and_a_math_constant_a_number() {
    // `Math.f(x)` of the realm's `Math`: `MathF`, the call as written after it for the miss.
    typed("function f(x: number, y: number) { return Math.abs(x) + Math.max(x, y) }", "f", &["MathF", "GetProp", "CallM"], &[]);
    // Where its result flows into typed code: `MathNF`, the double with no conversion, then the
    // call as written and its `ToF64` for the miss; a lone variable is read from its register.
    typed("function f(x: f64, y: f64): f64 { return Math.sqrt(x) + Math.max(x, y) }", "f", &["MathNF", "GetProp", "CallM", "ToF64"], &["MathF"]);
    let d = dis("function f(x: f64): f64 { return Math.sqrt(x) }", "f");
    assert!(d.lines().any(|l| l.contains("MathNF") && l.contains("r1")), "the argument is not read from its register:\n{d}");
    // Not a function `MathF` has (the call, then `ToF64` / `ToI32`), nor in a generator.
    typed("function f(x: f64): f64 { return Math.sinh(x) + Math.imul(x, 2) }", "f", &["CallM", "ToF64", "ToI32"], &["MathNF", "MathF"]);
    typed("function* f(x: number) { const a = Math.abs(x); yield a }", "f", &["MathF"], &["MathNF"]);
    // `x.charCodeAt(i)`: `StrCodeAt` after the receiver and the argument, the method's read and
    // its call as written after it for the miss; not with another count of arguments.
    typed("function f(s: string, i: number) { return s.charCodeAt(i) }", "f", &["StrCodeAt", "GetProp", "CallM"], &[]);
    typed("function f(s: string) { return s.charCodeAt() + s.charCodeAt(1, 2) }", "f", &["CallM"], &["StrCodeAt"]);
    // Not a function `MathF` has, nor another count of arguments.
    typed("function f(x: number) { return Math.clz32(x) + Math.max(x, 1, 2) + Math.abs() }", "f", &["CallM"], &["MathF"]);
    // A constant of `Math` and arithmetic of constants: the number, in a typed place too.
    typed("function f(x: number) { return Math.PI * 2 * x }", "f", &["MulK"], &["GetMod", "GetProp", "Mul"]);
    typed("function f(x: f64): f64 { return x * (Math.PI / 180) }", "f", &["MulKF"], &["GetMod", "GetProp"]);
    typed("function f(x: number) { return x * (2 * 3.5) + (1 << 4) }", "f", &["MulK"], &["LoadI", "Mul", "Shl"]);
    // A module that binds a `Math` anywhere folds none of its constants.
    typed("function g(Math: any) { return Math }
function f(x: number) { return Math.PI * x }", "f", &["GetProp"], &[]);
    typed("function f(x: number) { return Math.PI * x }
Math = {} as any", "f", &["GetProp"], &[]);
}

#[test]
fn a_helper_made_before_any_code_runs_folds_before_its_statement() {
    // The class's method calls `gx`, defined after the class: every statement up to the helper's
    // runs no code, so no call of the method can come before the helper is made.
    let after = "class P { x: f64 = 0; constructor(x: number) { this.x = x }\n  m(o: P): number { return gx(o) * 2 + this.x } }\nconst K = 3, gx = (p: any) => p.x ?? p[0]\n";
    // The fold is a guarded read of `o` (r1) in the region; its code as written keeps the call.
    let folded = |d: &str| d.lines().any(|l| l.contains("GetFieldF") && l.split_whitespace().nth(3) == Some("r1"));
    let d = dis(after, "m");
    assert!(folded(&d), "not folded:\n{d}");
    // A statement before the helper that can run code (a call) keeps the call as written.
    let early = "class P { x: f64 = 0; constructor(x: number) { this.x = x }\n  m(o: P): number { return gx(o) * 2 + this.x } }\nconst K = Math.max(1, 2)\nconst gx = (p: any) => p.x ?? p[0]\n";
    let d = dis(early, "m");
    assert!(!folded(&d), "folded:\n{d}");
}

#[test]
fn a_typeof_test_is_one_instruction() {
    // `typeof x === "number"` in any form tests the tag: no string made, no comparison of strings.
    typed("function f(x: any) { return typeof x === \"number\" ? 1 : 2 }", "f", &["JNTypeOf"], &["TypeOf", "JEqK", "JNeK"]);
    typed("function f(x: any) { if (\"function\" == typeof x) return 1; return typeof x != \"string\" }", "f", &["JNTypeOf", "JTypeOf"], &["TypeOf", "JLooseEq", "JLooseNe"]);
    // A string `typeof` never gives folds: the operand is still read, nothing is tested.
    typed("function f(x: any) { return typeof x === \"integer\" }", "f", &["LoadPrim"], &["TypeOf", "JTypeOf", "JNTypeOf"]);
    // "bigint" is a tag like the others.
    typed("function f(x: any) { return typeof x === \"bigint\" ? 1 : 2 }", "f", &["JNTypeOf"], &["TypeOf", "JEqK"]);
    // Where inference narrows on the test, the consequent converts a number (no string either).
    typed("function f(v: any) { const s = typeof v === \"number\" ? v : 1; return s * 2 }", "f", &["JNTypeOf", "ToF64", "MulKF"], &["TypeOf"]);
    // `typeof` as a value stays the string.
    typed("function f(x: any) { return typeof x }", "f", &["TypeOf"], &["JTypeOf"]);
}

#[test]
fn a_literal_stored_into_a_dense_field_is_made_dense_where_it_is_made() {
    // `new M([...], true)`: the constructor's first use of `src` on that path is the store into its
    // `f64[]` field, so the literal is made dense at the call (`ToDense` after it).
    let m = "class M { m: f64[]; constructor(src?: number[], own?: boolean) { if (own) { this.m = src as f64[]; return } this.m = [0, 0] } }\n";
    typed(&format!("{m}function f(x: f64) {{ return new M([x, 1, 2], true) }}"), "f", &["NewArr", "ToDense"], &[]);
    typed(&format!("{m}function f(x: f64) {{ return new M([x, 1, 2], !0) }}"), "f", &["ToDense"], &[]);
    // A class expression's own name inside it (a bundler's `let y = class Mat4 { ... }`), and its
    // binding outside.
    let y = "let y = class M { m: f64[]; constructor(src?: number[], own?: boolean) { if (own) { this.m = src as f64[]; return } this.m = [0, 0] }
  mul(x: f64): M { return new M([x, 1, 2], !0) } }
";
    typed(y, "mul", &["NewArr", "ToDense"], &[]);
    typed(&format!("{y}function f(x: f64) {{ return new y([x, 1], true) }}"), "f", &["ToDense"], &[]);
    // Through a function that passes it on (`fromArray`), declared or not.
    typed(&format!("{m}const from = (a: number[]) => new M(a, true)\nfunction f(x: f64) {{ return from([x, 1]) }}"), "f", &["ToDense"], &[]);
    typed(&format!("{m}function from(a) {{ return new M(a, 1) }}\nfunction f(x: f64) {{ return from([x, 1]) }}"), "f", &["ToDense"], &[]);
    // Not: the flag is not a constant, false or missing; a method; a callee the module assigns; a
    // parameter declared `f64[]` that is only read; a constructor that names the parameter first.
    typed(&format!("{m}function f(x: f64, o: boolean) {{ return new M([x, 1], o) }}"), "f", &[], &["ToDense"]);
    typed(&format!("{m}function f(x: f64) {{ return new M([x, 1], false) }}"), "f", &[], &["ToDense"]);
    typed(&format!("{m}function f(x: f64) {{ return new M([x, 1]) }}"), "f", &[], &["ToDense"]);
    typed(&format!("{m}const o = {{ from: (a: number[]) => new M(a, true) }}\nfunction f(x: f64) {{ return o.from([x, 1]) }}"), "f", &[], &["ToDense"]);
    typed(&format!("{m}let from = (a: number[]) => new M(a, true)\nfrom = (a) => new M(a, true)\nfunction f(x: f64) {{ return from([x, 1]) }}"), "f", &[], &["ToDense"]);
    typed("function sum(a: f64[]) { let s = 0; for (let i = 0; i < a.length; i++) s += a[i]; return s }\nfunction f(x: f64) { return sum([x, 1]) }", "f", &[], &["ToDense"]);
    let w = "class W { m: f64[]; constructor(src: number[]) { src.push(1); this.m = src as f64[] } }\n";
    typed(&format!("{w}function f(x: f64) {{ return new W([x, 1]) }}"), "f", &[], &["ToDense"]);
}
