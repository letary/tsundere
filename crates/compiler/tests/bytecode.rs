//! The bytecode file (`tsundere_core::bytecode`): a module written and read back is the same module, a
//! file compiled for fewer globals loads with its slots moved, and no damaged file makes the
//! reader do anything but refuse it. The test net runs every case through a file as well (the
//! `bytecode` executor).

use tsundere_core::bytecode::{self, LoadError};
use tsundere_core::opcode::{self, Field, Layout};
use tsundere_core::{Module, Value};
use std::sync::Mutex;

// The compiler interns names in the runtime's process-wide state, which is not thread-safe.
static LOCK: Mutex<()> = Mutex::new(());

/// A program with one of each thing the file names its own way: property names, string
/// constants (one with a lone surrogate, one outside Latin-1), object literals, a regular
/// expression, a class with a private member, typed functions and slots, a handler, a closure,
/// array literals of constants (templates).
const PROGRAM: &str = r#"
const greeting = "hello", wide = "п\u{1F600}", lone = "\uD800";
const table = [[0.25, 0.1, -0.17277, 54.27046, 1e21, 5e-324], [1, -2, 2147483647, 4294967295, -0], [true, false, null, undefined, 1.5]];
let count: i32 = 0;
let scale: f64 = 1.5;
function area(w: f64, h: f64): f64 { return w * h * scale; }
function step(n: i32): i32 { return i32(n + 1); }
class Point {
    #secret = 1;
    x: number;
    y: number;
    constructor(x: number, y: number) { this.x = x; this.y = y; }
    get norm() { return Math.hypot(this.x, this.y) + this.#secret; }
    static has(o: object) { return #secret in o; }
}
function make(name: string) {
    let calls = 0;
    return { name, kind: "thing", 1: true, size: { w: 2, h: 3 }, call() { calls++; return calls; } };
}
function* numbers() { for (let i = 0; i < 3; i++) yield i; }
async function later() { try { await null; } catch (e) { print(e); } finally { count = step(count); } }
const o = make(greeting);
print(o.name, o.size.w, area(2, 3), /a+b/u.test("aab"), wide.length, lone.length, new Point(3, 4).norm, [...numbers()], table);
later();
"#;

fn globals() -> Vec<&'static str> {
    tsundere_builtins::REALM.global_names()
}

fn compile(src: &str) -> Module {
    tsundere_compiler::compile(src, "t.ts", &globals()).unwrap_or_else(|e| panic!("{e}"))
}

fn file(src: &str) -> Vec<u8> {
    bytecode::write(&compile(src), globals().len(), true).unwrap()
}

/// A program of tables as a bundle has them, in functions of their own: literals of decimals of
/// five digits (a smooth curve, noise), integers past int32, doubles of every kind (each written
/// as the shortest text that is it), -0, the infinities and the primitives.
fn tables() -> String {
    let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let list = |xs: Vec<String>| format!("[{}]", xs.join(","));
    let curve = list((0..3000).map(|i| format!("{:.5}", (i as f64 * 0.01).sin()).replace("0.", ".")).collect());
    let noise = list((0..3000).map(|_| format!("{:.5}", (next() % 600_000) as f64 / 1e5 - 3.0)).collect());
    let ints = list((0..2000).map(|_| ((next() % (1 << 40)) as i64 - (1 << 39)).to_string()).collect());
    let doubles = list(
        (0..4000)
            .map(|_| f64::from_bits(next()))
            .filter(|f| f.is_finite())
            .chain([f64::MAX, f64::MIN_POSITIVE, 5e-324, 2.2250738585072009e-308, 1e21, 1e22, 1e23, 0.1, 0.30000000000000004])
            .map(|f| format!("{f:?}"))
            .collect(),
    );
    let mixed = "[-0, 1e999, -1e999, true, false, null, undefined, !0, !1, void 0, 1, -1, 0.5, 2147483647, -2147483648, 2147483648]";
    format!(
        "function curve() {{ return {curve}; }}\nfunction noise() {{ return [{noise}, {ints}]; }}\nconst doubles = {doubles}, mixed = {mixed};\nprint(curve().length, noise()[1].length, doubles.length, mixed.length);\n"
    )
}

/// Two modules alike: the same functions, code, templates and slots, with the names, the
/// constants and the shapes each process's own.
fn same_module(m: &Module, back: &Module) {
    assert_eq!(tsundere_core::dis::module(m), tsundere_core::dis::module(back));
    assert_eq!(m.slots(), back.slots());
    assert_eq!(m.slot_types(), back.slot_types());
    assert_eq!(m.protos().len(), back.protos().len());
    for (a, b) in m.protos().iter().zip(back.protos()) {
        assert_eq!(a.code, b.code, "{}", a.name);
        assert_eq!((a.nparams, a.nregs, a.length, a.rest, a.flags, a.inst_slots), (b.nparams, b.nregs, b.length, b.rest, b.flags, b.inst_slots));
        assert_eq!(a.sig, b.sig);
        assert_eq!(a.upvals, b.upvals);
        // The templates bit for bit: a number's representation (an int32 or a double) included.
        let bits = |p: &tsundere_core::Proto| p.arrays.iter().map(|t| t.iter().map(|v| v.bits()).collect::<Vec<_>>()).collect::<Vec<_>>();
        assert_eq!(bits(a), bits(b), "{}", a.name);
        // The debug information: the sources, the positions, the real name.
        assert_eq!(a.debug(), b.debug(), "{}", a.name);
    }
}

#[test]
fn a_module_read_back_is_the_module_written() {
    let _l = LOCK.lock().unwrap();
    let m = compile(PROGRAM);
    let bytes = bytecode::write(&m, globals().len(), true).unwrap();
    assert!(bytecode::is_bytecode(&bytes));
    let back = bytecode::read(&bytes, &globals()).unwrap_or_else(|e| panic!("{e}"));
    same_module(&m, &back);
    assert!(m.protos().iter().map(|p| p.arrays.len()).sum::<usize>() >= 3, "the program has array templates");
    assert!(m.protos().iter().map(|p| p.debug().1.len()).sum::<usize>() > 0, "the program has positions");
    // And the same file from it.
    assert_eq!(bytes, bytecode::write(&back, globals().len(), true).unwrap());
}

/// A tree's real names and positions in two sources read back as they were: a class member's
/// real name (given in the file as its class's), a getter's, a constructor's, a function's, and
/// statements of a function from another source than the function's.
#[test]
fn real_names_and_sources_read_back() {
    use swc_ecma_ast::{ClassMember, Decl, ModuleItem, Stmt};
    let _l = LOCK.lock().unwrap();
    let cm: swc_common::sync::Lrc<swc_common::SourceMap> = Default::default();
    let mut tree = tsundere_compiler::parse(&cm, PROGRAM, "/src/program.ts").unwrap();
    // A statement of another file inlined into `later`, as a minifier does.
    let other = tsundere_compiler::parse(&cm, "\n\nprint('inlined');\n", "/src/other.ts").unwrap();
    let mut names = tsundere_compiler::RealNames::new();
    for item in tree.body.iter_mut() {
        match item {
            ModuleItem::Stmt(Stmt::Decl(Decl::Fn(f))) => {
                names.insert(f.function.span.lo, format!("{}Real", f.ident.sym));
                if &*f.ident.sym == "later"
                    && let (Some(body), ModuleItem::Stmt(s)) = (f.function.body.as_mut(), &other.body[0])
                {
                    body.stmts.insert(0, s.clone());
                }
            }
            ModuleItem::Stmt(Stmt::Decl(Decl::Class(c))) => {
                for m in &c.class.body {
                    match m {
                        ClassMember::Method(m) => {
                            let key = m.key.as_ident().unwrap().sym.to_string();
                            let accessor = if m.kind == swc_ecma_ast::MethodKind::Getter { "get " } else { "" };
                            names.insert(m.function.span.lo, format!("{accessor}{}.{key}", c.ident.sym));
                        }
                        ClassMember::Constructor(k) => {
                            names.insert(k.span.lo, format!("{}.constructor", c.ident.sym));
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    let (m, _) = tsundere_compiler::compile_tree(&tree, &cm, &globals(), &names, &Default::default(), &Default::default()).unwrap_or_else(|e| panic!("{e}"));
    let real: Vec<(&str, Option<&str>)> = m.protos().iter().map(|p| (p.name.as_str(), p.debug().2)).collect();
    for want in [("get norm", Some("get Point.norm")), ("has", Some("Point.has")), ("Point", Some("Point.constructor")), ("area", Some("areaReal"))] {
        assert!(real.contains(&want), "{want:?} in {real:?}");
    }
    let later = m.protos().iter().find(|p| p.name == "later").unwrap();
    let (sources, positions, _) = later.debug();
    let sources: Vec<&str> = sources.unwrap().iter().map(|s| s.name.as_str()).collect();
    assert!(positions.iter().any(|p| sources[p.source as usize] == "/src/other.ts" && p.line == 3));
    assert!(positions.iter().any(|p| sources[p.source as usize] == "/src/program.ts"));
    let bytes = bytecode::write(&m, globals().len(), true).unwrap();
    let back = bytecode::read(&bytes, &globals()).unwrap_or_else(|e| panic!("{e}"));
    same_module(&m, &back);
    assert_eq!(bytes, bytecode::write(&back, globals().len(), true).unwrap());
    // Neither source is the script: a preamble moves none of their lines.
    let headed = bytecode::read(&bytecode::with_preamble(&bytes, "// a\n// b\n").unwrap(), &globals()).unwrap();
    same_module(&m, &headed);
}

/// The debug section is the file's tail: the file written without it is the file with it cut
/// off, and loads, with no debug information (a stack names a function by its place).
#[test]
fn the_debug_section_comes_off_whole() {
    let _l = LOCK.lock().unwrap();
    let m = compile(PROGRAM);
    let with = bytecode::write(&m, globals().len(), true).unwrap();
    let without = bytecode::write(&m, globals().len(), false).unwrap();
    let (size, at) = bytecode::debug_size(&with).unwrap();
    assert!(size > 0 && at + size == with.len());
    assert_eq!(&with[..at], &without[..]);
    assert_eq!(bytecode::debug_size(&without), Some((0, without.len())));
    let back = bytecode::read(&without, &globals()).unwrap_or_else(|e| panic!("{e}"));
    assert!(back.protos().iter().all(|p| p.debug() == (None, &[][..], None)));
    // The same module but for that, which writes the same file.
    assert_eq!(tsundere_core::dis::module(&m), tsundere_core::dis::module(&back));
    assert_eq!(without, bytecode::write(&back, globals().len(), true).unwrap());
    // A preamble keeps the section where it is, after the module.
    let headed = bytecode::with_preamble(&with, "// a\n// b\n").unwrap();
    assert_eq!(bytecode::debug_size(&headed).unwrap().0, size);
}

/// A table's numbers are the compiler's after the file, bit for bit, however the writer put each
/// (a decimal, the 8 bytes of a double, the difference from the one before); so are the values
/// no literal makes but a template may hold (the two NaNs a constant may be).
#[test]
fn a_table_reads_back_bit_for_bit() {
    let _l = LOCK.lock().unwrap();
    let m = compile(&tables());
    let bytes = bytecode::write(&m, globals().len(), true).unwrap();
    let back = bytecode::read(&bytes, &globals()).unwrap_or_else(|e| panic!("{e}"));
    same_module(&m, &back);
    assert!(m.protos().iter().map(|p| p.arrays.iter().map(|t| t.len()).sum::<usize>()).sum::<usize>() > 10_000);
    assert_eq!(bytes, bytecode::write(&back, globals().len(), true).unwrap());
    // The JS text of the tables is larger than the file of the whole program.
    assert!(bytes.len() * 2 < tables().len(), "{} bytes for {} of text", bytes.len(), tables().len());

    let mut m = compile("print([1.5, 2.5, 3.5]);");
    let main = m.main();
    unsafe {
        let t = &mut m.protos_mut()[main].arrays[0];
        t[0] = Value::from_bits(f64::NAN.to_bits());
        t[1] = Value::from_bits(0xFFF8_0000_0000_0000);
        t[2] = Value::number(5.0);
    }
    let bytes = bytecode::write(&m, globals().len(), true).unwrap();
    let back = bytecode::read(&bytes, &globals()).unwrap_or_else(|e| panic!("{e}"));
    same_module(&m, &back);
}

#[test]
fn a_file_for_fewer_globals_loads_with_its_slots_moved() {
    let _l = LOCK.lock().unwrap();
    let bytes = file(PROGRAM);
    let same = bytecode::read(&bytes, &globals()).unwrap();
    // A realm with one more global, in front of the others: every slot is one further.
    let mut more = vec!["aNewGlobal"];
    more.extend(globals());
    let moved = bytecode::read(&bytes, &more).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(moved.slots()[0], "aNewGlobal");
    assert_eq!(&moved.slots()[1..], same.slots());
    let mut slots = 0;
    for (a, b) in same.protos().iter().zip(moved.protos()) {
        let mut pc = 0;
        while pc < a.code.len() {
            let op = opcode::op_of(a.code[pc]);
            match opcode::form(op).layout {
                Layout::Abx(_, Field::Slot) => {
                    assert_eq!(opcode::bx(a.code[pc]) + 1, opcode::bx(b.code[pc]), "{op:?} in {}", a.name);
                    assert_eq!(a.code[pc] & 0xffff, b.code[pc] & 0xffff);
                    slots += 1;
                }
                _ => assert_eq!(a.code[pc], b.code[pc], "{op:?} in {}", a.name),
            }
            assert_eq!(a.code[pc + 1..pc + opcode::len(op)], b.code[pc + 1..pc + opcode::len(op)]);
            pc += opcode::len(op);
        }
    }
    assert!(slots > 10, "the program reads and writes module slots");
    // A realm without a global the file names refuses it by that name.
    let fewer: Vec<&str> = globals().into_iter().filter(|g| *g != "Math").collect();
    match bytecode::read(&bytes, &fewer) {
        Err(LoadError::Global(name)) => assert_eq!(name, "Math"),
        other => panic!("{:?}", other.map(|_| ())),
    }
}

#[test]
fn another_version_is_told_from_a_damaged_file() {
    let _l = LOCK.lock().unwrap();
    let bytes = file("print(1)");
    assert!(matches!(bytecode::read(b"print(1)", &globals()), Err(LoadError::NotBytecode)));
    for at in [4, 8] {
        let mut other = bytes.clone();
        other[at] ^= 1;
        assert!(matches!(bytecode::read(&other, &globals()), Err(LoadError::Version)));
    }
    let mut longer = bytes.clone();
    longer.push(0);
    assert!(matches!(bytecode::read(&longer, &globals()), Err(LoadError::Malformed(_))));
}

#[test]
fn a_module_that_has_run_is_not_written() {
    let _l = LOCK.lock().unwrap();
    // An instruction in a cached form stands for any module the interpreter has touched.
    let mut m = compile("const o = { a: 1 }; print(o.a);");
    unsafe {
        let p = &mut m.protos_mut()[0];
        let mut pc = 0;
        while opcode::op_of(p.code[pc]) != opcode::Op::GetProp {
            pc += opcode::len(opcode::op_of(p.code[pc]));
        }
        p.code[pc + 3] = 1;
    }
    assert!(bytecode::write(&m, globals().len(), true).is_err());
}

/// No cut file loads but the one cut where the debug section starts: the module without it.
#[test]
fn no_cut_file_loads() {
    let _l = LOCK.lock().unwrap();
    let bytes = file(PROGRAM);
    let (_, module_end) = bytecode::debug_size(&bytes).unwrap();
    for n in 0..bytes.len() {
        assert_eq!(bytecode::read(&bytes[..n], &globals()).is_ok(), n == module_end, "the first {n} bytes");
    }
}

/// `rounds` damaged copies of the file, one change each, chosen by a generator with a fixed
/// seed: a byte replaced, a bit flipped, a run of bytes zeroed or copied from elsewhere, four
/// bytes made 0xff (a varint that goes on, a count made huge). The reader returns for each (a
/// module only when the verifier accepted it); it never panics and never reserves memory a
/// count asked for that the file does not hold. How many it accepted and refused.
fn damage(bytes: &[u8], rounds: usize) -> (usize, usize) {
    let mut seed: u64 = 0x9e3779b97f4a7c15;
    let mut next = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let (mut accepted, mut refused) = (0, 0);
    for _ in 0..rounds {
        let mut b = bytes.to_vec();
        let at = 12 + next(b.len() - 12);
        match next(5) {
            0 => b[at] = next(256) as u8,
            1 => b[at] ^= 1 << next(8),
            2 => {
                let n = next(16).min(b.len() - at);
                b[at..at + n].fill(0);
            }
            3 => {
                let n = next(16).min(b.len() - at);
                let from = next(b.len() - n);
                b.copy_within(from..from + n, at);
            }
            _ => {
                let n = 4.min(b.len() - at);
                b[at..at + n].fill(0xff);
            }
        }
        match bytecode::read(&b, &globals()) {
            Ok(_) => accepted += 1,
            Err(_) => refused += 1,
        }
    }
    (accepted, refused)
}

#[test]
fn a_damaged_file_is_refused_or_verified() {
    let _l = LOCK.lock().unwrap();
    // Most changes land in names and strings, which any bytes are; the rest must be told.
    let (accepted, refused) = damage(&file(PROGRAM), 30_000);
    assert!(accepted > 1000 && refused > 1000, "{accepted} accepted, {refused} refused");
    // A file of tables: most changes land in a template's numbers, which mostly stay numbers
    // (another value, the same count), the rest in its counts and forms.
    let (accepted, refused) = damage(&file(&tables()), 10_000);
    assert!(accepted > 1000 && refused > 1000, "{accepted} accepted, {refused} refused");
}

/// `fits` is `read`'s first answer: a file of this version, whatever its preamble.
#[test]
fn a_file_of_this_version_fits() {
    let _l = LOCK.lock().unwrap();
    let bytes = file("print(1)");
    assert!(bytecode::fits(&bytes));
    assert!(bytecode::fits(&bytecode::with_preamble(&bytes, "// a\n").unwrap()));
    for at in [4, 8] {
        let mut other = bytes.clone();
        other[at] ^= 1;
        assert!(!bytecode::fits(&other));
    }
    assert!(!bytecode::fits(b"print(1)"));
    assert!(!bytecode::fits(&bytes[..6]));
}
