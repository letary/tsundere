//! The operand fields of the bytecode have fixed widths, and the encoders do not check them: a
//! program past a field's limit must be rejected ("function too large"), never encoded into the
//! neighbouring field (a constant index past 16 bits used to load constant 0: a string where a
//! typed f64 was proved). The programs are generated: each is hundreds of kilobytes of source,
//! too large for `tests/cases`.

use std::fmt::Write;
use std::sync::Mutex;

// The compiler interns names in the runtime's process-wide state, which is not thread-safe.
static LOCK: Mutex<()> = Mutex::new(());

fn compile(src: &str) -> Result<(), String> {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    tsundere_compiler::compile(src, "t.js", &tsundere_builtins::REALM.global_names()).map(|_| ())
}

#[track_caller]
fn rejects(src: &str, msg: &str) {
    match compile(src) {
        Ok(()) => panic!("accepted a program past a limit ({msg})"),
        Err(e) => assert!(e.contains(msg), "wrong error: {e} (expected {msg})"),
    }
}

#[track_caller]
fn accepts(src: &str) {
    if let Err(e) = compile(src) {
        panic!("rejected a program at a limit: {e}");
    }
}

/// A function with `n` distinct constants, the last one a string.
fn constants(n: usize) -> String {
    let mut s = String::from("function f() {\n  let x;\n");
    for i in 0..n - 1 {
        writeln!(s, "  x = {i}.5;").unwrap();
    }
    s.push_str("  x = \"the last one\";\n}\n");
    s
}

#[test]
fn constant_index() {
    accepts(&constants(65536));
    rejects(&constants(65537), "function too large: more than 65536 constants");
}

/// A function with `n` distinct array literals of constants (`NewArrK`'s Bx).
fn templates(n: usize) -> String {
    let mut s = String::from("function f() {\n  let x;\n");
    for i in 0..n {
        writeln!(s, "  x = [{i}, 1];").unwrap();
    }
    s.push_str("}\n");
    s
}

#[test]
fn array_template_index() {
    accepts(&templates(65536));
    rejects(&templates(65537), "function too large: more than 65536 array literals of constants");
}

/// `n` module-level bindings besides the builtin globals.
fn slots(n: usize) -> String {
    (0..n).map(|i| format!("let v{i} = 0;\n")).collect()
}

#[test]
fn module_slot_index() {
    let free = 65536 - tsundere_builtins::REALM.global_names().len();
    accepts(&slots(free));
    rejects(&slots(free + 1), "more than 65536 module-level bindings");
}

/// `n` functions besides the module's own, as expressions (a declaration would take a slot).
fn functions(n: usize) -> String {
    "(() => 0);\n".repeat(n)
}

#[test]
fn proto_index() {
    accepts(&functions(65536));
    rejects(&functions(65537), "more than 65536 functions in the module");
}

#[test]
fn jump_offset() {
    // A loop body of more than 2^23 words: the backward `Jmp` cannot reach the top. A property
    // read is six words.
    let chain = ".a".repeat(100);
    let mut s = String::from("function f(o) {\n  for (;;) {\n");
    for _ in 0..(1 << 23) / 600 + 1 {
        writeln!(s, "    o{chain};").unwrap();
    }
    s.push_str("  }\n}\n");
    rejects(&s, "function too large: a jump past 2^23 instructions");
}

/// A function that captures `n` variables, declared in two enclosing functions (a frame has at
/// most 250 registers).
fn captures(n: usize) -> String {
    let (outer, inner) = (n / 2, n - n / 2);
    let mut s = String::from("function a() {\n");
    for i in 0..outer {
        writeln!(s, "  let a{i} = {i};").unwrap();
    }
    s.push_str("  function b() {\n");
    for i in 0..inner {
        writeln!(s, "    let b{i} = {i};").unwrap();
    }
    s.push_str("    return () => {\n      let s = 0;\n");
    for i in 0..outer {
        writeln!(s, "      s += a{i};").unwrap();
    }
    for i in 0..inner {
        writeln!(s, "      s += b{i};").unwrap();
    }
    s.push_str("      return s;\n    };\n  }\n  return b();\n}\nprint(a()());\n");
    s
}

#[test]
fn upvalue_count() {
    accepts(&captures(255));
    rejects(&captures(256), "function too large: more than 255 captured variables");
}
