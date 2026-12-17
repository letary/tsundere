//! An element's number field read in a converting context (`a[i].x`, `a[0].x` of a predicted class
//! array): one instruction, `GetElemFN` (the index in a register) or `GetElemFNI` (an index up to
//! 127 in C), its last AUX word the slot and the field's kind (`f64`, `interp::ELEM_FIELD_I32`, a
//! property declared `number`: `interp::ELEM_FIELD_PROP`). These
//! check where the instruction is and where the two it replaces stay, that a module with it
//! verifies, runs and round-trips through a bytecode file, and that the verifier rejects it
//! malformed. The test net (tests/cases/elem-field-*.ts) checks what it computes.

use std::sync::Mutex;

use tsundere_core::opcode::{self, Op, enc_abc};

// The compiler interns names in the runtime's process-wide state, which is not thread-safe.
static LOCK: Mutex<()> = Mutex::new(());

fn globals() -> Vec<&'static str> {
    tsundere_builtins::REALM.global_names()
}

/// The disassembly of the function `name` in a disassembly.
fn function<'a>(dis: &'a str, name: &str) -> &'a str {
    dis.split("fn #").find(|f| f.split_whitespace().nth(1) == Some(name)).unwrap_or_else(|| panic!("no function {name} in\n{dis}"))
}

/// The opcodes of a function's disassembly that read an element or a field, in order.
fn reads(f: &str) -> Vec<String> {
    f.lines()
        .filter_map(|l| l.split_whitespace().nth(1))
        .filter(|op| op.starts_with("GetElem") || op.starts_with("GetField") || *op == "GetPropN")
        .map(String::from)
        .collect()
}

#[track_caller]
fn expect(dis: &str, name: &str, want: &[&str]) {
    let f = function(dis, name);
    assert_eq!(reads(f), want, "in:\n{f}");
}

fn build(src: &str) -> (tsundere_core::Module, String) {
    let m = tsundere_compiler::compile(src, "t.ts", &globals()).unwrap_or_else(|e| panic!("{e}"));
    let _vm = tsundere_core::Vm::new(&tsundere_builtins::REALM);
    tsundere_core::verify::verify(&m).unwrap_or_else(|e| panic!("{e}"));
    let dis = tsundere_core::dis::module(&m);
    (m, dis)
}

/// What a module leaves uncaught (its last statement throws its results as a string).
fn run(module: tsundere_core::Module) -> String {
    let mut vm = tsundere_core::Vm::new(&tsundere_builtins::REALM);
    vm.run_module(module).unwrap_err()
}

const SRC: &str = "
class P {
  x: f64 = 0; y: f64 = 0; n: i32 = 0;
  constructor(x: f64, y: f64) { this.x = x; this.y = y; this.n = 3; }
}
function sum(a: P[]): number { let s: f64 = 0; for (let i = 0; i < a.length; i++) s += a[i].x * a[i].y; return s; }
function first(a: P[]): number { let s: f64 = 0; s += a[0].x - a[1].x; return s; }
function far(a: P[]): number { let s: f64 = 0; s += a[127].x; return s; }
function count(a: P[], i: number): number { let s: f64 = 0; s += a[i].n; return s; }
function held(a: P[], i: number): number { let s: f64 = 0; const p = a[i]; s += p.x + p.y; return s; }
function other(a: P[]): number { let s: f64 = 0; s += a[128].x + a[-1].x + a[0.5].x; return s; }
function plain(a: P[], i: number) { return a[i].x; }
class H { x: number; constructor(x: number) { this.x = x; } }
function hint(a: H[], i: number): number { let s: f64 = 0; s += a[i].x - a[0].x; return s; }
interface I { x: f64; y: f64 }
function iface(a: I[], i: number): number { let s: f64 = 0; s += a[i].x * a[1].y; return s; }
const ps = [new P(1, 2), new P(3, 4)];
throw [sum(ps), first(ps), count(ps, 1), held(ps, 0), plain(ps, 1), hint([new H(2), new H(7)], 1), iface([{ x: 2, y: 3 }, { x: 4, y: 5 }], 0)].join('|');
";

#[test]
fn an_elements_field_is_one_instruction() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (_, dis) = build(SRC);
    expect(&dis, "sum", &["GetElemFN", "GetElemFN"]);
    expect(&dis, "first", &["GetElemFNI", "GetElemFNI"]);
    expect(&dis, "far", &["GetElemFNI"]);
    // An `i32` field: the kind bit, shown after the slot.
    expect(&dis, "count", &["GetElemFN"]);
    assert!(function(&dis, "count").contains("GetElemFN r4 r1 r2 .n m2 i32"), "{dis}");
    assert!(function(&dis, "first").contains("GetElemFNI r4 r1 #0 .x m0\n"), "{dis}");
    // The element in a variable keeps its two reads; another constant index (past 127, negative,
    // fractional) is read as written; a read whose value goes to no typed place is a declared
    // field's.
    expect(&dis, "held", &["GetElem", "GetFieldNF", "GetFieldNF"]);
    expect(&dis, "other", &["GetElem", "GetFieldNF", "GetElem", "GetFieldNF", "GetElem", "GetFieldNF"]);
    expect(&dis, "plain", &["GetElem", "GetFieldD"]);
    // A field declared `number`: `GetPropN`'s read, the kind shown after the slot.
    expect(&dis, "hint", &["GetElemFN", "GetElemFNI"]);
    assert!(function(&dis, "hint").contains(".x m0 number\n"), "{dis}");
    // An array of an interface type predicts its elements as a class array does.
    expect(&dis, "iface", &["GetElemFN", "GetElemFNI"]);
}

#[test]
fn it_runs_and_round_trips_through_a_bytecode_file() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (m, dis) = build(SRC);
    let back = {
        let _vm = tsundere_core::Vm::new(&tsundere_builtins::REALM);
        let bytes = tsundere_core::bytecode::write(&m, globals().len(), true).unwrap_or_else(|e| panic!("{e}"));
        tsundere_core::bytecode::read(&bytes, &globals()).unwrap_or_else(|e| panic!("{e}"))
    };
    assert_eq!(tsundere_core::dis::module(&back), dis);
    assert_eq!(run(back), "14|-2|3|3|3|5|10");
    assert_eq!(run(m), "14|-2|3|3|3|5|10");
}

/// The function `name`'s first instruction `op`: (function, pc).
fn find(m: &tsundere_core::Module, name: &str, op: Op) -> (usize, usize) {
    let f = m.protos().iter().position(|p| p.name == name).unwrap_or_else(|| panic!("no function {name}"));
    let code = &m.protos()[f].code;
    let mut pc = 0;
    while pc < code.len() {
        let o = opcode::op_of(code[pc]);
        if o == op {
            return (f, pc);
        }
        pc += opcode::len(o);
    }
    panic!("no {op:?} in {name}");
}

/// `SRC` compiled, changed by `change` at `name`'s first `op`, rejected by the verifier for a
/// reason that contains `why`.
#[track_caller]
fn rejects(name: &str, op: Op, why: &str, change: impl FnOnce(&mut [u32], usize, u32)) {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut m = tsundere_compiler::compile(SRC, "t.ts", &globals()).unwrap_or_else(|e| panic!("{e}"));
    let _vm = tsundere_core::Vm::new(&tsundere_builtins::REALM);
    let (f, pc) = find(&m, name, op);
    let nregs = m.protos()[f].nregs as u32;
    change(unsafe { &mut m.protos_mut()[f].code }, pc, nregs);
    match tsundere_core::verify::verify(&m) {
        Ok(()) => panic!("accepted after the change:\n{}", tsundere_core::dis::module(&m)),
        Err(e) => assert!(e.to_string().contains(why), "rejected for another reason: {e} (expected {why:?})"),
    }
}

#[test]
fn the_verifier_rejects_it_malformed() {
    // A slot word with bits that are neither the slot nor the kind.
    rejects("sum", Op::GetElemFN, "has bits that mean nothing", |code, pc, _| code[pc + 4] |= 1 << 10);
    // Two kinds at once.
    rejects("sum", Op::GetElemFN, "has bits that mean nothing", |code, pc, _| code[pc + 4] |= 3 << 8);
    // A cache that is not empty.
    rejects("sum", Op::GetElemFN, "not empty at load", |code, pc, _| code[pc + 2] = 0x1234);
    // A name that is no atom.
    rejects("first", Op::GetElemFNI, "names nothing", |code, pc, _| code[pc + 1] = u32::MAX >> 1);
    // The index's register past the frame's.
    rejects("sum", Op::GetElemFN, "r250", |code, pc, _| code[pc] = (code[pc] & 0x00ff_ffff) | 250 << 24);
    // The index's register read before it is written.
    rejects("count", Op::GetElemFN, "holds nothing", |code, pc, n| {
        let w = code[pc];
        code[pc] = enc_abc(Op::GetElemFN, opcode::a(w) as u32, opcode::b(w) as u32, n - 1);
    });
    // Its result, a double, read as an int32 (`AddF r3 r3 r4` made `WToF r3 r4`).
    rejects("count", Op::GetElemFN, "should hold", |code, pc, _| {
        let at = pc + opcode::len(Op::GetElemFN);
        let w = code[at];
        assert_eq!(opcode::op_of(w), Op::AddF);
        code[at] = enc_abc(Op::WToF, opcode::a(w) as u32, opcode::c(w) as u32, 0);
    });
}
