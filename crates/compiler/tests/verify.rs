//! The bytecode verifier (`tsundere_core::verify`): it accepts what the compiler emits, and rejects each
//! kind of bytecode the interpreter could not run safely: here one hand-made instance of each,
//! made by changing the compiler's output, and the shapes the mutation fuzzer found
//! (`tests/verify-fuzz.ts`). The test net runs every case with the verifier as well (the
//! `verify` executor).

use tsundere_core::opcode::{self, Op, enc_abc, enc_abx, enc_j};
use tsundere_core::verify::verify;
use tsundere_core::{Module, SlotTy, Value};
use std::sync::Mutex;

// The compiler interns names in the runtime's process-wide state, which is not thread-safe.
static LOCK: Mutex<()> = Mutex::new(());

fn compile(src: &str) -> Module {
    tsundere_compiler::compile(src, "t.ts", &tsundere_builtins::REALM.global_names()).unwrap_or_else(|e| panic!("{e}"))
}

/// The function named `name` and the word of its `n`th instruction `op` (0: the first).
fn find(m: &Module, name: &str, op: Op, n: usize) -> (usize, usize) {
    let f = m.protos().iter().position(|p| p.name == name).unwrap_or_else(|| panic!("no function {name}"));
    let code = &m.protos()[f].code;
    let mut pc = 0;
    let mut seen = 0;
    while pc < code.len() {
        let o = opcode::op_of(code[pc]);
        if o == op {
            if seen == n {
                return (f, pc);
            }
            seen += 1;
        }
        pc += opcode::len(o);
    }
    panic!("no {op:?} #{n} in {name}:\n{}", tsundere_core::dis::module(m));
}

/// Compiles `src`, which must verify, changes it with `change`, and checks that the verifier
/// rejects the result with a reason that contains `why`.
#[track_caller]
fn rejects(src: &str, why: &str, change: impl FnOnce(&mut Module)) {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut m = compile(src);
    if let Err(e) = verify(&m) {
        panic!("the compiler's output is rejected: {e}\n{}", tsundere_core::dis::module(&m));
    }
    change(&mut m);
    match verify(&m) {
        Ok(()) => panic!("accepted after the change:\n{}", tsundere_core::dis::module(&m)),
        Err(e) => assert!(e.to_string().contains(why), "rejected for another reason: {e} (expected {why:?})"),
    }
}

/// Rewrites the word at (f, pc).
fn set(m: &mut Module, (f, pc): (usize, usize), w: u32) {
    unsafe { m.protos_mut()[f].code[pc] = w };
}

fn word(m: &Module, (f, pc): (usize, usize)) -> u32 {
    m.protos()[f].code[pc]
}

/// The same instruction with opcode `op`.
fn with_op(w: u32, op: Op) -> u32 {
    (w & !0xff) | op as u32
}

#[test]
fn accepts_the_compilers_output() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for src in [
        "let s = 0; for (let i = 0; i < 10; i++) { s += i; } print(s);",
        "function* g() { const x = yield 1; try { yield x; } finally { print('f'); } } for (const v of g()) print(v);",
        "async function f(xs) { for await (const x of xs) print(x); } f([1, 2]);",
        "class A { #x = 1; static s = 2; get x() { return this.#x; } } class B extends A { y = 3; } print(new B().x);",
        "function f(x: f64, n: i32): f64 { let s: f64 = x; for (let i: i32 = 0; i < n; i++) { s = s * 0.5 + 1; } return s; } print(f(2, 10));",
        "let c: f64 = 1.5; function g(): f64 { return c * 2; } const h = () => { let k: i32 = 3; return () => k; }; print(g(), h()());",
        "const o = { a: 1, ...{ b: 2 }, ['c' + 1]: 3 }; const { a, ...rest } = o; for (const k in rest) print(k);",
        "function f(...xs) { return [...xs, ...'ab']; } print(f(1, 2), new Array(...[3]));",
        "label: for (const x of [1, 2]) { try { if (x) continue label; } catch (e) { throw e; } finally { print(x); } }",
        // An async function that reads `new.target` (NEW_TARGET without CTOR: test262).
        "async function f() { return new.target; } f();",
        // Array literals of constants (`NewArrK`), one in a spread call.
        "const t = [1, 2.5, -0, true, null, undefined]; t.push(3); print(Math.max(...[1, 2, 3]), [[1, 2], [3, 4]]);",
        // Computed field names, `super(...)` and `new.target` in arrows, writes through `super`
        // (`SuperBase`, `GetRecv`, `SetRecv`), a literal's `super` and `__proto__` (`DefProp` 16).
        "class A { ['k' + 1] = 1; static ['s'] = 2; } class B extends A { constructor() { (() => super())(); super.x = 1; super['y'] += 2; super.z++; } } \
         const o = { __proto__: {}, m() { return super.x; } }; print(new B().k1, o.m(), (function () { return (() => new.target)(); })());",
        // A key converted once for a read and its write (`GetElemKey`), a pattern's key at once
        // (`ToKey` C = 1).
        "const o = { a: 1 }; const k = 'a'; o[k] += 1; o[k]++; o[k] ??= 2; const { [k]: v, ...r } = o; print(o.a, v, r);",
        // Returns of undefined (`RetUndef`): falling off the end, `return;`, in a generator, and
        // a derived constructor's, which returns `this` (`DerivedRet`).
        "function f(x) { if (x) return; print(x); } function* g() { yield 1; return; } class A {} class B extends A { constructor() { super(); return; } } print(f(0), [...g()], new B());",
        // `new F(...)`, the callee its own new target (`NewSelf`), and `new` with another
        // (`super(...)`: `New`).
        "class A { constructor(x) { this.x = x; } } class B extends A { constructor() { super(2); } } print(new A(1).x, new B().x, new Map().size);",
        // Elements at a constant index (`GetElemI`).
        "const a = [1, 2]; const o = { 0: 'z' }; print(a[0], a[1], a[127], o[0], 'ab'[1], a['1'], a[-1], a[1.5]);",
    ] {
        let m = compile(src);
        if let Err(e) = verify(&m) {
            panic!("rejected: {e}\n{src}\n{}", tsundere_core::dis::module(&m));
        }
    }
}

/// `Module::verified`: the safe constructor runs the verifier.
#[test]
fn the_safe_constructor_verifies() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (protos, main, slots, types) = compile("function f(x) { return x + 1; } print(f(1));").into_parts();
    let m = Module::verified(protos, main, slots, types).expect("the compiler's output verifies");
    let (mut protos, main, slots, types) = m.into_parts();
    let f = protos.iter().position(|p| p.name == "f").unwrap();
    protos[f].code[0] = 0xfe;
    let e = Module::verified(protos, main, slots, types).err().expect("a bad opcode is refused");
    assert!(e.to_string().contains("is no opcode"), "{e}");
}

#[test]
fn rejects_broken_structure() {
    // An opcode that is none.
    rejects("print(1);", "is no opcode", |m| {
        let at = find(m, "<main>", Op::RetUndef, 0);
        set(m, at, 0xfe);
    });
    // A jump into the middle of an instruction (a property's cache words).
    rejects("function f(o) { if (o) return o.x; return 1; }", "which is no instruction", |m| {
        let at = find(m, "f", Op::JmpIfNot, 0);
        let (f, pc) = find(m, "f", Op::GetProp, 0);
        let off = (pc + 2) as i32 - (at.1 as i32 + 2);
        set(m, (at.0, at.1 + 1), off as u32);
        let _ = f;
    });
    // The code ends inside an instruction.
    rejects("function f(o) { return o.x; }", "the code ends first", |m| {
        let (f, pc) = find(m, "f", Op::GetProp, 0);
        unsafe { m.protos_mut()[f].code.truncate(pc + 3) };
    });
    // A property instruction in a cached form at load.
    rejects("function f(o) { return o.x; }", "never in a function's code at load", |m| {
        let at = find(m, "f", Op::GetProp, 0);
        set(m, at, with_op(word(m, at), Op::GetPropOwn));
    });
    // A cache that is not empty.
    rejects("function f(o) { return o.x; }", "not empty at load", |m| {
        let (f, pc) = find(m, "f", Op::GetProp, 0);
        set(m, (f, pc + 2), 0x1234);
    });
    // `Halt` in a function.
    rejects("function f() {}", "the VM's own", |m| {
        let at = find(m, "f", Op::RetUndef, 0);
        set(m, at, enc_abc(Op::Halt, 0, 0, 0));
    });
    // `NewObj` with a shape that is not a literal's.
    rejects("const o = { a: 1 };", "not the shape of an object literal", |m| {
        let (f, pc) = find(m, "<main>", Op::NewObj, 0);
        set(m, (f, pc + 1), 0x1000);
    });
    // An atom that names nothing.
    rejects("function f(o) { return o.x; }", "which names nothing", |m| {
        let (f, pc) = find(m, "f", Op::GetProp, 0);
        set(m, (f, pc + 1), 0x7fff_fff0);
    });
    // A register past the frame.
    rejects("function f(x) { return x; }", "past the", |m| {
        let at = find(m, "f", Op::Ret, 0);
        let n = m.protos()[at.0].nregs as u32;
        set(m, at, enc_abc(Op::Ret, n, n, 0));
    });
    // A return that releases fewer registers than the frame has.
    rejects("function f(x) { return x; }", "releases", |m| {
        let at = find(m, "f", Op::Ret, 0);
        set(m, at, word(m, at) - (1 << 16));
    });
    // The same for a return of undefined, and one that releases more.
    rejects("function f(x) { print(x); }", "releases", |m| {
        let at = find(m, "f", Op::RetUndef, 0);
        set(m, at, word(m, at) - (1 << 16));
    });
    rejects("function f(x) { print(x); }", "releases", |m| {
        let at = find(m, "f", Op::RetUndef, 0);
        set(m, at, word(m, at) + (1 << 16));
    });
    // A return of undefined with a register in its unused field.
    rejects("function f(x) { print(x); }", "the field is not used", |m| {
        let at = find(m, "f", Op::RetUndef, 0);
        set(m, at, word(m, at) | 1 << 8);
    });
    // `GetElemI`'s object past the frame.
    rejects("function f(a) { return a[0]; }", "past the", |m| {
        let at = find(m, "f", Op::GetElemI, 0);
        let n = m.protos()[at.0].nregs as u32;
        let w = word(m, at);
        set(m, at, enc_abc(Op::GetElemI, opcode::a(w) as u32, n, opcode::c(w) as u32));
    });
    // A handler whose range does not start on an instruction.
    rejects("function f(o) { try { return o.x; } catch (e) { return 0; } }", "not a run of instructions", |m| {
        let f = m.protos().iter().position(|p| p.name == "f").unwrap();
        unsafe { m.protos_mut()[f].handlers[0].start += 1 };
    });
}

#[test]
fn rejects_constants_no_literal_makes() {
    // A NaN with a payload is a double, but `-x` flips it into a tagged pointer.
    rejects("function f() { return -1.5; }", "is not a number, a primitive, a string or a BigInt", |m| {
        let f = m.protos().iter().position(|p| p.name == "f").unwrap();
        let k = unsafe { &mut m.protos_mut()[f].k };
        if k.is_empty() {
            k.push(Value::number(0.0));
        }
        k[0] = unsafe { Value::from_bits(0x7FF8_0000_DEAD_BEEF) };
    });
}

#[test]
fn rejects_array_templates_no_literal_makes() {
    // An index past the function's templates.
    rejects("function f() { return [1, 2, 3]; }", "past the 1 the function has", |m| {
        let at = find(m, "f", Op::NewArrK, 0);
        set(m, at, enc_abx(Op::NewArrK, opcode::a(word(m, at)) as u32, 1));
    });
    // A value a template may not hold: `NewArrK` copies it without a count, so a string, a
    // pointer or a VM pattern would be released by an array that never counted it.
    // A string (`None`), a NaN with a payload, a hole, an object's pointer, a symbol.
    let bad = [None, Some(0x7FF8_0000_DEAD_BEEF), Some(0xFFFC_0000_0000_0103), Some(0xFFF8_0000_0000_1000), Some(0xFFFD_0000_0000_0001)];
    for bits in bad {
        rejects("function f() { const s = 'str'; return [1, 2.5, 3, s]; } function g() { return [1, 2.5, 3]; }", "is not a number or a primitive", |m| {
            let g = m.protos().iter().position(|p| p.name == "g").unwrap();
            let v = match bits {
                Some(b) => unsafe { Value::from_bits(b) },
                // The string constant of `f`: a live cell the template would not count.
                None => {
                    let f = m.protos().iter().position(|p| p.name == "f").unwrap();
                    *m.protos()[f].k.iter().find(|v| v.is_string()).unwrap()
                }
            };
            unsafe { m.protos_mut()[g].arrays[0][1] = v };
        });
    }
}

#[test]
fn rejects_registers_read_before_they_are_written() {
    // A call window's link, a raw return address, read as a value after the call.
    rejects("function f(g) { const r = g(); return r; }", "is read as a value but holds nothing", |m| {
        let at = find(m, "f", Op::Ret, 0);
        let (f, pc) = find(m, "f", Op::Call, 0);
        let w = opcode::a(word(m, (f, pc))) as u32;
        let n = m.protos()[f].nregs as u32;
        set(m, at, enc_abc(Op::Ret, w + 1, n, 0));
    });
    // A register a suspension did not keep.
    rejects("function* g(x) { const y = x + 1; yield y; return y; }", "holds nothing", |m| {
        let at = find(m, "g", Op::Yield, 0);
        set(m, at, word(m, at) & !(0xff << 16));
    });
}

#[test]
fn rejects_kinds_mixed_up() {
    // A typed opcode on a dynamic value: the raw bits of an object would come out as a pointer.
    rejects("function f(x) { return x * 2.5; }", "should hold an f64", |m| {
        let at = find(m, "f", Op::MulK, 0);
        set(m, at, with_op(word(m, at), Op::MulKF));
    });
    // A value read as a cell.
    rejects("function f(x) { return x; }", "is read as a cell", |m| {
        let at = find(m, "f", Op::Ret, 0);
        let a = opcode::a(word(m, at)) as u32;
        let f = at.0;
        unsafe {
            let code = &mut m.protos_mut()[f].code;
            code.insert(at.1, enc_abc(Op::GetCell, a, 1, 0));
        }
    });
    // A cell read as a value.
    rejects("function f(x) { const g = () => x; return x; }", "is read as a value but holds a cell", |m| {
        let at = find(m, "f", Op::Ret, 0);
        let n = m.protos()[at.0].nregs as u32;
        set(m, at, enc_abc(Op::Ret, 1, n, 0));
    });
    // `GetElemI`'s object a cell (its key is the instruction's own).
    rejects("function f(a) { const g = () => a; return a[0]; }", "is read as a value but holds a cell", |m| {
        let at = find(m, "f", Op::GetElemI, 0);
        let w = word(m, at);
        set(m, at, enc_abc(Op::GetElemI, opcode::a(w) as u32, 1, opcode::c(w) as u32));
    });
    // A typed cell written with a dynamic value.
    rejects("function f(x) { let c: f64 = 1.5; const g = () => c; c = f64(x); return g; }", "is written as a cell of a value", |m| {
        let at = find(m, "f", Op::ToF64, 0);
        set(m, at, with_op(word(m, at), Op::ToNum));
    });
    // An iterator's state read as a value (it can be the VM's `GENERATOR` pattern).
    rejects("function f(xs) { for (const x of xs) print(x); }", "holds an iterator's state", |m| {
        let (f, pc) = find(m, "f", Op::IterInit, 0);
        let it = opcode::a(word(m, (f, pc))) as u32;
        let at = find(m, "f", Op::RetUndef, 0);
        let n = m.protos()[f].nregs as u32;
        set(m, at, enc_abc(Op::Ret, it + 1, n, 0));
    });
    // An iterator whose two registers are not one pair: an array walk read as an object.
    rejects("function f(xs, ys) { for (const x of xs) for (const y of ys) print(x, y); }", "should hold an iterator", |m| {
        let at = find(m, "f", Op::IterNext, 0);
        let b = opcode::b(word(m, at)) as u32;
        set(m, at, (word(m, at) & !(0xff << 16)) | (b + 1) << 16);
    });
    // `IterNextPair`'s iterator that is not one pair, and its names written over its iterator (the
    // loop's next step finds none).
    rejects("function f(m) { for (const [k, v] of m) print(k, v); }", "should hold an iterator", |m| {
        let at = find(m, "f", Op::IterNextPair, 0);
        let w = word(m, at);
        set(m, at, (w & !(0xff << 24)) | (opcode::c(w) as u32 + 1) << 24);
    });
    rejects("function f(m) { for (const [k, v] of m) print(1); }", "should hold an iterator", |m| {
        let at = find(m, "f", Op::IterNextPair, 0);
        let w = word(m, at);
        set(m, at, enc_abc(Op::IterNextPair, opcode::c(w) as u32, opcode::b(w) as u32, opcode::c(w) as u32));
    });
    // A for..in's keys read as a value (a program holding them could put a number in).
    rejects("function f(o) { for (const k in o) print(k); }", "holds a for..in's keys", |m| {
        let (f, pc) = find(m, "f", Op::ForIn, 0);
        let it = opcode::a(word(m, (f, pc))) as u32;
        let at = find(m, "f", Op::RetUndef, 0);
        let n = m.protos()[f].nregs as u32;
        set(m, at, enc_abc(Op::Ret, it, n, 0));
    });
    // A spread call's argument list that is no array.
    rejects("function f(g, xs) { return g(...xs); }", "should hold a new array", |m| {
        let at = find(m, "f", Op::NewArr, 0);
        set(m, at, enc_abc(Op::LoadPrim, opcode::a(word(m, at)) as u32, 0, 0));
    });
    // `Class` on what is not the class constructor just made.
    rejects("class A {}", "not a class constructor just made", |m| {
        let at = find(m, "<main>", Op::Closure, 0);
        let a = opcode::a(word(m, at)) as u32;
        set(m, at, enc_abc(Op::LoadPrim, a, 0, 0));
    });
    // A literal's `__proto__` definition (`DefProp` mode 16) with another mode bit.
    rejects("const o = { a: 1, __proto__: null };", "is no definition", |m| {
        let at = find(m, "<main>", Op::DefProp, 0);
        set(m, at, (word(m, at) & 0x00ff_ffff) | 17 << 24);
    });
    // `GetElemKey`'s key register past the frame.
    rejects("function f(o, k) { o[k] += 1; }", "passes the", |m| {
        let at = find(m, "f", Op::GetElemKey, 0);
        let n = m.protos()[at.0].nregs as u32;
        let w = word(m, at);
        set(m, at, enc_abc(Op::GetElemKey, n - 1, opcode::b(w) as u32, opcode::c(w) as u32));
    });
    // The base of a write through `super` taken from a register nothing wrote yet (the value's,
    // evaluated after it).
    rejects("const o = { m() { super.x = 1; } };", "holds nothing", |m| {
        let at = find(m, "m", Op::SuperBase, 0);
        let a = opcode::a(word(m, at)) as u32;
        set(m, at, enc_abc(Op::SuperBase, a, a + 1, 0));
    });
}

#[test]
fn rejects_frames_broken() {
    // `Yield` in a function no generator resumes.
    rejects("function f(x) { return x; }", "may not be a generator's", |m| {
        let at = find(m, "f", Op::Ret, 0);
        let w = word(m, at);
        unsafe { m.protos_mut()[at.0].code.insert(at.1, enc_abc(Op::Yield, opcode::a(w) as u32, 1, 0)) };
    });
    // `GenStart` in a function that is no generator.
    rejects("function f(x) { return x; }", "in a function with flags", |m| {
        let at = find(m, "f", Op::Ret, 0);
        unsafe { m.protos_mut()[at.0].code.insert(at.1, enc_abc(Op::GenStart, 0, 1, 0)) };
    });
    // `new` keeping its object inside its window: the constructor's frame would overwrite it.
    rejects("function f(C) { return new C(); }", "not below the window", |m| {
        let at = find(m, "f", Op::NewSelf, 0);
        let w = word(m, at);
        set(m, at, enc_abc(Op::NewSelf, opcode::a(w) as u32, opcode::b(w) as u32, opcode::a(w) as u32 + 3));
    });
    // The same of `New`, whose new target is the window's `this` slot (`super(...)`).
    rejects("class A {} class B extends A { constructor() { super(); } }", "not below the window", |m| {
        let at = find(m, "B", Op::New, 0);
        let w = word(m, at);
        set(m, at, enc_abc(Op::New, opcode::a(w) as u32, opcode::b(w) as u32, opcode::a(w) as u32 + 3));
    });
    // `NewSelf` of a callee nothing wrote (its load made a jump to the next instruction).
    rejects("function f(C) { return new C(); }", "holds nothing", |m| {
        let at = find(m, "f", Op::Move, 0);
        set(m, at, enc_j(Op::Jmp, 0));
    });
    // A closure capturing a register that holds no cell (`new_closure` counts it as one).
    rejects("function f(x) { const g = () => x; return g; }", "which holds", |m| {
        let g = m.protos().iter().position(|p| p.name == "g").unwrap();
        unsafe { m.protos_mut()[g].upvals[0].1 = 0 };
    });
}

#[test]
fn rejects_typed_functions_misused() {
    // A typed function called with fewer arguments than its parameters (`fill_missing` would
    // give it undefined for an f64): its `CallT` made a `GetMod` of its slot (where its argument's
    // load was) and a `Call` of none.
    rejects("function f(x: f64): f64 { return x * 2; } print(f(1));", "takes 1 arguments", |m| {
        let at = find(m, "<main>", Op::CallT, 0);
        let w = word(m, at);
        let a = opcode::a(w) as u32;
        set(m, (at.0, at.1 - 1), enc_abx(Op::GetMod, a, opcode::bx(w) as u32));
        set(m, at, enc_abc(Op::Call, a, 0, 0));
    });
    // A typed function's closure as a value: any caller could pass it anything (its slot read
    // into the register `print` takes, the call gone).
    rejects("function f(x: f64): f64 { return x * 2; } print(f(1));", "holds the typed function", |m| {
        let at = find(m, "<main>", Op::CallT, 0);
        let w = word(m, at);
        set(m, (at.0, at.1 - 1), enc_abx(Op::GetMod, opcode::a(w) as u32, opcode::bx(w) as u32));
        set(m, at, enc_j(Op::Jmp, 0));
    });
    // `CallT` of a slot that holds no typed function: it would read whatever the slot holds.
    rejects("function f(x: f64): f64 { return x * 2; } print(f(1));", "holds no typed function", |m| {
        let at = find(m, "<main>", Op::CallT, 0);
        let w = word(m, at);
        let print = m.slots().iter().position(|n| n == "print").unwrap() as u32;
        set(m, at, enc_abx(Op::CallT, opcode::a(w) as u32, print));
    });
    // A typed function that returns undefined (a `return` of its f64 made a `RetUndef`).
    rejects("function f(x: f64): f64 { return x * 2; } print(f(1));", "returns undefined from a function that returns an f64", |m| {
        let at = find(m, "f", Op::Ret, 0);
        let n = m.protos()[at.0].nregs as u32;
        set(m, at, enc_abc(Op::RetUndef, 0, n, 0));
    });
    // A typed slot written with a dynamic value.
    rejects("let s: f64 = 0; function f(x) { s = f64(x); }", "should hold an f64", |m| {
        let at = find(m, "f", Op::ToF64, 0);
        set(m, at, with_op(word(m, at), Op::ToNum));
    });
    // A slot said to hold a function that is not typed.
    rejects("function f(x) { return x; }", "no typed function", |m| {
        let s = m.slots().iter().position(|n| n == "f").unwrap();
        unsafe { m.slot_types_mut()[s] = SlotTy::Fn(0) };
    });
}

/// A class's `new` made without its call (`NewStruct`) and its fields defined at once
/// (`InitFields`), and the values of its fields they write (`Proto::layout_values`): one for each
/// layout field, no heap value (nothing counts it), a number's field's of its kind (the slot's
/// invariant); and `NewStruct` names only a class with them, `InitFields` is only in its
/// constructor.
#[test]
fn rejects_layout_values_misused() {
    const SRC: &str = "class V { x: f64 = 0; n: i32 = 1; tag = 3; constructor(x: number) { this.x = x } }\nfunction f(a: number): V { return new V(a) }\nprint('s', f(1).tag);";
    let v = |m: &Module| m.protos().iter().position(|p| p.name == "V").unwrap();
    // The compiler's: the values, and the site.
    {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let m = compile(SRC);
        let p = &m.protos()[v(&m)];
        assert_eq!((p.layout_fields.len(), p.layout_values.len()), (3, 3));
        let _ = find(&m, "f", Op::NewStruct, 0);
        let _ = find(&m, "V", Op::InitFields, 0);
    }
    // An `F64` field's value an int32, an `I32` field's a double: a typed read would take the
    // slot for the other.
    rejects(SRC, "no constant a field of kind F64", |m| {
        let f = v(m);
        unsafe { m.protos_mut()[f].layout_values[0] = Value::int(2) };
    });
    rejects(SRC, "no constant a field of kind I32", |m| {
        let f = v(m);
        unsafe { m.protos_mut()[f].layout_values[1] = Value::number(1.5) };
    });
    // A string (one of the module's constants): a heap value no count is held for.
    rejects(SRC, "no constant a field of kind Dyn", |m| {
        let f = v(m);
        let s = m.protos().iter().flat_map(|p| p.k.iter()).copied().find(|k| k.is_string()).expect("a string constant in the module");
        unsafe { m.protos_mut()[f].layout_values[2] = s };
    });
    // One value fewer than the fields.
    rejects(SRC, "layout values for 3 layout fields", |m| {
        let f = v(m);
        unsafe { m.protos_mut()[f].layout_values = Box::new([Value::number(0.0), Value::int(1)]) };
    });
    // A class without the values: `NewStruct` and `InitFields` would write what nothing says.
    rejects(SRC, "no base class", |m| {
        let f = v(m);
        unsafe { m.protos_mut()[f].layout_values = Box::new([]) };
    });
    // `InitFields` in a function that is no class's constructor with them.
    rejects(SRC, "no base class's constructor with its fields' values", |m| {
        let (f, pc) = find(m, "V", Op::InitFields, 0);
        let w = m.protos()[f].code[pc];
        let g = m.protos().iter().position(|p| p.name == "f").unwrap();
        let k = m.protos()[g].code.iter().position(|&i| opcode::op_of(i) == Op::NewStruct).unwrap();
        // The `NewStruct`'s first two words become an `InitFields` that jumps to the next word.
        set(m, (g, k), (w & !0xff00) | (opcode::a(m.protos()[g].code[k]) as u32) << 8);
        set(m, (g, k + 1), 0);
    });
    // A field given an argument past the window.
    rejects(SRC, "takes argument", |m| {
        let (f, pc) = find(m, "f", Op::NewStruct, 0);
        set(m, (f, pc + 2), 0x0000_0001);
    });
    // A field given no argument that names one.
    rejects(SRC, "takes no argument", |m| {
        let (f, pc) = find(m, "f", Op::NewStruct, 0);
        set(m, (f, pc + 2), 0x0000_0010);
    });
}

/// What the verifier cannot prove is tested where the interpreter uses it. The fuzzer's first
/// holes, 75 crashes of one shape: the new target of a `new` (then a copy of the callee the
/// compiler made in the window's `this` slot) made a number, which a native constructor read
/// as an object when it made the instance. Bytecode cannot say "this register is a copy of that
/// one", so `construct` tests it: the program gets a TypeError. Here `new F()`'s `NewSelf`, which
/// makes the copy itself, is made a `New` of a number.
#[test]
fn a_new_target_that_is_no_constructor_is_a_type_error() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut m = compile("print(new Error('x').message);");
    let (f, pc) = find(&m, "<main>", Op::NewSelf, 0);
    let w = opcode::a(word(&m, (f, pc))) as u32;
    let new = with_op(word(&m, (f, pc)), Op::New);
    set(&mut m, (f, pc), new);
    unsafe { m.protos_mut()[f].code.insert(pc, enc_abx(Op::LoadI, w + 3, 5)) };
    verify(&m).expect("a value in the new target's slot verifies");
    let mut vm = tsundere_core::Vm::new(&tsundere_builtins::REALM);
    assert_eq!(vm.run_module(m), Err("TypeError: 5 is not a constructor".to_string()));
}

/// A global's slot made typed (the fuzzer's `slot type` change of one of the realm's first slots):
/// the slot holds the realm's value, which no typed read may assume. With a VM the verifier knows
/// the realm and refuses it; a module not verified is refused when it is loaded, with the same
/// reason, where the VM used to stop on an internal error. So is a module compiled for other
/// globals.
#[test]
fn a_typed_global_slot_is_refused() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let typed = |m: &mut Module| unsafe { m.slot_types_mut()[0] = SlotTy::F64 };
    let mut m = compile("print(1);");
    typed(&mut m);
    // No VM: the verifier cannot tell the globals' slots from the others.
    verify(&m).expect("no realm to check the globals against");
    let mut vm = tsundere_core::Vm::new(&tsundere_builtins::REALM);
    let e = verify(&m).expect_err("a VM's realm names the globals").to_string();
    assert!(e.contains("slot 0 is the global `print`, which cannot be typed"), "{e}");
    let e = vm.run_module(m).expect_err("loading refuses it too");
    assert!(e.contains("slot 0 is the global `print`, which cannot be typed"), "{e}");
    let (protos, main, mut slots, types) = compile("print(2);").into_parts();
    slots.swap(0, 1);
    let m = unsafe { Module::new(protos, main, slots, types) };
    let e = verify(&m).expect_err("other globals").to_string();
    assert!(e.contains("compiled for other globals"), "{e}");
    let e = vm.run_module(m).expect_err("loading refuses it too");
    assert!(e.contains("compiled for other globals"), "{e}");
}

/// Host imports (docs/host-imports.md): a table no compiler makes, an import's slot written or
/// shared, a typed call (`CallI`) whose slot, mode or arguments are not its import's.
#[test]
fn rejects_imports_misused() {
    let src = "declare module \"host:gl\" { function sum4(id: u32, x: f32, y: f32, z: f32): f64; function name(id: u32): string; }\n\
               import { sum4, name } from \"host:gl\";\nlet s: f64 = sum4(1, 0.5, 0.5, 0.5);\nprint(s, name(1));";
    let calli = |m: &Module| find(m, "<main>", Op::CallI, 0);
    let slot_of = |m: &Module, name: &str| m.slots().iter().position(|s| s == name).unwrap();
    // The table: a bridge named twice, an import past its bridges, one imported twice, a type no
    // program declares.
    rejects(src, "named twice", |m| unsafe {
        let b = m.imports().bridges[0].clone();
        m.imports_mut().bridges.push(b);
    });
    rejects(src, "past the bridges", |m| unsafe { m.imports_mut().functions[0].bridge = 7 });
    rejects(src, "imported twice", |m| unsafe { m.imports_mut().functions[1].name = "sum4".into() });
    rejects(src, "no declared parameter", |m| unsafe { m.imports_mut().functions[0].sig.as_mut().unwrap().params[0].kind = tsundere_core::host::TypeKind::Context });
    // An import is one slot's type: a second slot of it, or none.
    rejects(src, "is the type of 2 slots", |m| unsafe {
        let s = slot_of(m, "s");
        m.slot_types_mut()[s] = SlotTy::Host(0);
    });
    rejects(src, "is the type of 0 slots", |m| unsafe {
        let s = slot_of(m, "sum4");
        m.slot_types_mut()[s] = SlotTy::Dyn;
    });
    rejects(src, "past the module's 2 imports", |m| unsafe {
        let s = slot_of(m, "s");
        m.slot_types_mut()[s] = SlotTy::Host(5);
    });
    // Nothing writes an import's slot.
    rejects(src, "import 0's", |m| {
        let at = find(m, "<main>", Op::GetMod, 0);
        let w = word(m, at);
        set(m, at, enc_abx(Op::SetMod, opcode::a(w) as u32, slot_of(m, "sum4") as u32));
    });
    // `CallI`: of another slot, of an import whose signature is no typed call's, with a mode that
    // is not its signature's, with an argument not of its representation.
    rejects(src, "holds no import", |m| {
        let at = calli(m);
        let w = word(m, at);
        set(m, at, enc_abx(Op::CallI, opcode::a(w) as u32, slot_of(m, "s") as u32));
    });
    rejects(src, "no typed call's", |m| {
        let at = calli(m);
        let w = word(m, at);
        set(m, at, enc_abx(Op::CallI, opcode::a(w) as u32, slot_of(m, "name") as u32));
    });
    rejects(src, "not its signature's", |m| {
        let (f, pc) = calli(m);
        set(m, (f, pc + 1), tsundere_core::imports::calli_mode(4, tsundere_core::imports::Rep::I32));
    });
    rejects(src, "names no representation", |m| {
        let (f, pc) = calli(m);
        set(m, (f, pc + 1), 4 | 7 << 8);
    });
    rejects(src, "should hold an i32", |m| {
        // The first argument (`id: u32`, an int32) loaded as a double.
        let (f, pc) = calli(m);
        let a = opcode::a(word(m, (f, pc))) as u32;
        let load = (0..pc).rev().find(|&p| opcode::a(word(m, (f, p))) == a as usize + 4 && opcode::op_of(word(m, (f, p))) == Op::LoadI).expect("the id's load");
        let k = m.protos()[f].k.iter().position(|v| v.is_double()).expect("a double constant") as u32;
        set(m, (f, load), enc_abx(Op::LoadK, a + 4, k));
    });
    rejects(src, "should hold", |m| {
        // `x: f32`, a double, given an int32.
        let (f, pc) = calli(m);
        let a = opcode::a(word(m, (f, pc))) as u32;
        let _ = (f, pc);
        let w = enc_abx(Op::LoadI, a + 5, 1);
        let load = (0..pc).rev().find(|&p| opcode::op_of(word(m, (f, p))) == Op::LoadK && opcode::a(word(m, (f, p))) == a as usize + 5).expect("x's load");
        set(m, (f, load), w);
    });
}
