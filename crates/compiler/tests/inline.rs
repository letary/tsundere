//! Inlined calls by a bundler's table (`TypeTable::targets`, `src/compile/inline.rs`): a small
//! method's or getter's body at the site its table names, behind a guard, gives what the call
//! gives; a wrong target costs the guard only; what may not be inlined is not; the guards survive
//! the verifier and the bytecode file.

use std::collections::HashMap;
use std::sync::Mutex;

use swc_common::sync::Lrc;
use swc_common::{BytePos, SourceMap};
use swc_ecma_ast::*;
use swc_ecma_visit::{Visit, VisitWith};
use tsundere_compiler::{Target, TargetKind, TypeTable};

// The compiler interns names in the runtime's process-wide state, which is not thread-safe.
static LOCK: Mutex<()> = Mutex::new(());

fn globals() -> Vec<&'static str> {
    tsundere_builtins::REALM.global_names()
}

/// Where a tree's members and sites start: each class member's function by `Class.member`, each
/// call `x.name(...)` and read `x.name` by the name.
#[derive(Default)]
struct Places {
    members: HashMap<String, BytePos>,
    calls: Vec<(String, BytePos)>,
    reads: Vec<(String, BytePos)>,
    class: Vec<String>,
}

impl Visit for Places {
    fn visit_class_decl(&mut self, c: &ClassDecl) {
        self.class.push(c.ident.sym.to_string());
        c.visit_children_with(self);
        self.class.pop();
    }
    fn visit_class_method(&mut self, m: &ClassMethod) {
        if let (Some(class), PropName::Ident(id)) = (self.class.last(), &m.key) {
            self.members.insert(format!("{class}.{}", id.sym), m.function.span.lo);
        }
        m.visit_children_with(self);
    }
    fn visit_call_expr(&mut self, c: &CallExpr) {
        if let Callee::Expr(e) = &c.callee
            && let Expr::Member(m) = &**e
            && let MemberProp::Ident(id) = &m.prop
        {
            self.calls.push((id.sym.to_string(), id.span.lo));
            m.obj.visit_with(self);
            c.args.visit_with(self);
            return;
        }
        c.visit_children_with(self);
    }
    fn visit_member_expr(&mut self, m: &MemberExpr) {
        if let MemberProp::Ident(id) = &m.prop {
            self.reads.push((id.sym.to_string(), id.span.lo));
        }
        m.visit_children_with(self);
    }
}

/// The tree of `src` (a `.ts` file when `ts`) and the table that names, for each `(name, member,
/// kind)`, `Class.member` as the target of every call (a method) or read (a getter) of `name`.
fn tree(src: &str, ts: bool, names: &[(&str, &str, TargetKind)]) -> (Module, Lrc<SourceMap>, TypeTable) {
    let cm: Lrc<SourceMap> = Default::default();
    let m = tsundere_compiler::parse(&cm, src, if ts { "/app.ts" } else { "/app.js" }).unwrap_or_else(|e| panic!("{e}"));
    let mut p = Places::default();
    m.visit_with(&mut p);
    let mut types = TypeTable::default();
    for (name, member, kind) in names {
        let func = *p.members.get(*member).unwrap_or_else(|| panic!("no member {member}"));
        let sites = if *kind == TargetKind::Method { &p.calls } else { &p.reads };
        for (n, at) in sites {
            if n == name {
                types.targets.insert(*at, Target { func, kind: *kind });
            }
        }
    }
    (m, cm, types)
}

/// The module of the tree, verified, and its disassembly.
fn build(m: &Module, cm: &Lrc<SourceMap>, types: &TypeTable) -> (tsundere_core::Module, String) {
    let (module, _) = tsundere_compiler::compile_tree(m, cm, &globals(), &HashMap::new(), types, &Default::default()).unwrap_or_else(|e| panic!("{e}"));
    let _vm = tsundere_core::Vm::new(&tsundere_builtins::REALM);
    tsundere_core::verify::verify(&module).unwrap_or_else(|e| panic!("{e}"));
    let dis = tsundere_core::dis::module(&module);
    (module, dis)
}

/// What a module leaves uncaught (its last statement throws its results as a string).
fn run(module: tsundere_core::Module) -> String {
    let mut vm = tsundere_core::Vm::new(&tsundere_builtins::REALM);
    vm.run_module(module).unwrap_err()
}

/// The module through a bytecode file, written and read back (the reader verifies it).
fn through_file(module: &tsundere_core::Module) -> tsundere_core::Module {
    let _vm = tsundere_core::Vm::new(&tsundere_builtins::REALM);
    let bytes = tsundere_core::bytecode::write(module, globals().len(), true).unwrap_or_else(|e| panic!("{e}"));
    tsundere_core::bytecode::read(&bytes, &globals()).unwrap_or_else(|e| panic!("{e}"))
}

/// The disassembly of the function named `name`.
fn function<'a>(dis: &'a str, name: &str) -> &'a str {
    dis.split("fn #").find(|f| f.split_whitespace().nth(1) == Some(name)).unwrap_or_else(|| panic!("no function {name} in\n{dis}"))
}

/// The result of `src` with the table of `names`, which must have inlined (`guards` of each kind
/// at least), and without one: the same, through a bytecode file too.
fn same(src: &str, ts: bool, names: &[(&str, &str, TargetKind)], guards: (usize, usize)) -> String {
    let (m, cm, types) = tree(src, ts, names);
    let (plain, _) = build(&m, &cm, &TypeTable::default());
    let (inlined, dis) = build(&m, &cm, &types);
    let (fns, getters) = (dis.matches("GuardFn").count(), dis.matches("GuardGetter").count());
    assert!(fns >= guards.0 && getters >= guards.1, "{fns} GuardFn, {getters} GuardGetter in\n{dis}");
    let filed = through_file(&inlined);
    let want = run(plain);
    assert_eq!(run(inlined), want, "{src}");
    assert_eq!(run(filed), want, "{src} (through a bytecode file)");
    want
}

const VEC: &str = "
    class Vec {
      constructor(x, y) { this.x = x; this.y = y; }
      dot(o) { return this.x * o.x + this.y * o.y; }
      cross(o) { return this.x * o.y - this.y * o.x; }
      get len() { return Math.sqrt(this.x * this.x + this.y * this.y); }
      get sum() { return this.x + this.y; }
    }
    class Sub extends Vec {
      dot(o) { return -1; }
      get len() { return -2; }
    }
    class Other {
      constructor(x) { this.x = x; this.y = 0; }
      dot(o) { return 'other' + this.x; }
      get len() { return 'olen'; }
    }
    function f(xs) {
      const out = [];
      for (const v of xs) out.push(v.dot(xs[0]), v.len);
      return out.join(' ');
    }
    throw f([new Vec(3, 4), new Sub(1, 2), new Other(5), new Vec(1, 1)]) + ' ' + f([new Vec(6, 8)]);";

/// A method and a getter the table names are inlined, and give what the calls give, for a
/// receiver of the class, of a subclass that overrides them and of another class with members of
/// those names (each of which misses the guard).
#[test]
fn a_named_method_and_getter_give_what_the_calls_give() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let got = same(VEC, false, &[("dot", "Vec.dot", TargetKind::Method), ("len", "Vec.len", TargetKind::Getter)], (1, 1));
    assert_eq!(got, "25 5 -1 -2 other5 olen 7 1.4142135623730951 100 10");
}

/// A target that names another function (`cross` for `dot`, `sum` for `len`), a function of the
/// other kind, or one that cannot be inlined, costs the guard at most: the results are the calls'.
#[test]
fn a_wrong_target_costs_the_guard_only() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let want = "25 5 -1 -2 other5 olen 7 1.4142135623730951 100 10";
    assert_eq!(same(VEC, false, &[("dot", "Vec.cross", TargetKind::Method), ("len", "Vec.sum", TargetKind::Getter)], (1, 1)), want);
    // A method named for a read, a getter for a call: not inlined.
    let (m, cm, types) = tree(VEC, false, &[("dot", "Vec.len", TargetKind::Method), ("len", "Vec.dot", TargetKind::Getter)]);
    let (module, dis) = build(&m, &cm, &types);
    assert!(!dis.contains("Guard"), "{dis}");
    assert_eq!(run(module), want);
    // A subclass's member (Sub.dot), which is the right one for its instances only.
    assert_eq!(same(VEC, false, &[("dot", "Sub.dot", TargetKind::Method), ("len", "Sub.len", TargetKind::Getter)], (1, 1)), want);
}

/// What is not inlined: a method into itself, a body with what reads its own frame (`arguments`,
/// a closure, `super`, a private name, `try`), a call with more arguments than the parameters, a
/// body past the size; the calls run as written.
#[test]
fn what_is_not_inlined() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let src = "
        class Base { hi() { return 'base'; } }
        class K extends Base {
          #p = 7;
          fact(n) { return n <= 1 ? 1 : n * this.fact(n - 1); }
          args() { return arguments.length; }
          closure(x) { return [1, 2].map((y) => y + x).join(); }
          sup() { return super.hi(); }
          priv() { return this.#p; }
          guarded(x) { try { return x.y; } catch (e) { return 'caught'; } }
          one(a) { return a; }
          long(a) { let s = 0; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; s += a; return s; }
        }
        const k = new K();
        throw [k.fact(5), k.args(1, 2), k.closure(1), k.sup(), k.priv(), k.guarded(null), k.one(1, 2), k.long(1)].join(' ');";
    let names: Vec<(&str, &str, TargetKind)> =
        ["fact", "args", "closure", "sup", "priv", "guarded", "one", "long"].iter().map(|n| (*n, Box::leak(format!("K.{n}").into_boxed_str()) as &str, TargetKind::Method)).collect();
    let (m, cm, types) = tree(src, false, &names);
    let (module, dis) = build(&m, &cm, &types);
    // `fact` is inlined into the module's code once (its own call inside it is not), nothing else.
    assert_eq!(dis.matches("GuardFn").count(), 1, "{dis}");
    assert!(!function(&dis, "fact").contains("Guard"), "{dis}");
    assert_eq!(run(module), "120 2 2,3 base 7 caught 1 96");
}

/// A getter read off a variable: the body's `this` is the variable's own register (no copy of the
/// receiver), also where the read's result goes to that variable and where the body returns
/// `this`; a body that does more with `this` than read it gets its copy.
#[test]
fn a_getter_reads_its_receiver_in_place() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let src = "
        class N {
          constructor(v, next) { this.v = v; this.n = next; }
          get next() { return this.n; }
          get self() { return this; }
          get val() { if (this.v > 1) return this.v * 2; return this.v; }
          get pair() { return [this, this.v].length; }
        }
        function walk(p) { let s = 0; while (p) { s += p.val; p = p.next; } return s; }
        function self(p) { const q = p.self; p = p.self; return q === p && p.val; }
        function pair(p) { return p.pair; }
        const l = new N(1, new N(2, new N(3, null)));
        throw walk(l) + ' ' + self(l) + ' ' + pair(l) + ' ' + walk({ val: 5, next: null });";
    let names =
        [("next", "N.next", TargetKind::Getter), ("self", "N.self", TargetKind::Getter), ("val", "N.val", TargetKind::Getter), ("pair", "N.pair", TargetKind::Getter)];
    assert_eq!(same(src, false, &names, (0, 6)), "11 1 2 5");
    let (m, cm, types) = tree(src, false, &names);
    let (_, dis) = build(&m, &cm, &types);
    assert!(!function(&dis, "walk").contains("Move"), "{dis}");
    assert!(function(&dis, "pair").contains("Move"), "{dis}");
}

/// A body inlined into one inlined: a getter that calls a method, in a function's loop.
#[test]
fn nested_bodies() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let src = "
        class P {
          constructor(v) { this.v = v; }
          inc(k) { return this.v + k; }
          get next() { return this.inc(1); }
          twice() { return this.next * 2; }
        }
        function f(ps) { let s = 0; for (const p of ps) s += p.twice(); return s; }
        throw f([new P(1), new P(2)]) + ' ' + new P('a').twice();";
    let names = [("inc", "P.inc", TargetKind::Method), ("next", "P.next", TargetKind::Getter), ("twice", "P.twice", TargetKind::Method)];
    assert_eq!(same(src, false, &names, (2, 1)), "10 NaN");
    let (m, cm, types) = tree(src, false, &names);
    let (_, dis) = build(&m, &cm, &types);
    // In `f`: `twice`, and in it `next`, and in that `inc`, which is past the depth.
    let f = function(&dis, "f");
    assert_eq!((f.matches("GuardFn").count(), f.matches("GuardGetter").count()), (1, 1), "{f}");
}

/// Declared types: a method's `f64` parameters are gates at the inlined body's entry (a string
/// given is a number there, as in the call), its result held to its type; typed fields read
/// through `this`; an `i32` result as an index.
#[test]
fn typed_parameters_and_results() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let src = "
        class V {
          x: f64 = 0
          y: f64 = 0
          constructor(x: f64, y: f64) { this.x = x; this.y = y }
          dot(o: V): f64 { return this.x * o.x + this.y * o.y }
          scale(k: f64): f64 { return this.x * k + 0.5 }
          slot(i: i32): i32 { return i & 3 }
        }
        function f(vs: V[]): f64 {
          let s: f64 = 0
          for (let i = 0; i < vs.length; i++) s += vs[i].dot(vs[0]) + vs[i].scale(2)
          return s
        }
        const vs = [new V(1, 2), new V(3, 4)]
        const k: any = '3'
        throw [f(vs), vs[1].scale(k), vs[0].scale(k + 1), [10, 20, 30, 40][vs[0].slot(6)]].join(' ')";
    let names = [("dot", "V.dot", TargetKind::Method), ("scale", "V.scale", TargetKind::Method), ("slot", "V.slot", TargetKind::Method)];
    assert_eq!(same(src, true, &names, (3, 0)), "25 9.5 31.5 30");
}

/// The guards in a bytecode file: their function and miss written, a getter's cache left out;
/// read back, the module is the same.
#[test]
fn the_bytecode_file_keeps_the_guards() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (m, cm, types) = tree(VEC, false, &[("dot", "Vec.dot", TargetKind::Method), ("len", "Vec.len", TargetKind::Getter)]);
    let (module, dis) = build(&m, &cm, &types);
    let back = through_file(&module);
    let shapes = |d: &str| d.lines().filter(|l| !l.contains("shape 0x")).collect::<Vec<_>>().join("\n");
    assert_eq!(shapes(&tsundere_core::dis::module(&back)), shapes(&dis));
}

/// The verifier's rules of the guards (`verify/structure.rs`, `verify/flow/rules.rs`): their
/// function one of the module's, their miss on an instruction, their register read as a value, a
/// getter's name an atom and its cache empty at load.
#[test]
fn the_verifier_holds_the_guards() {
    use tsundere_core::opcode::{self, Op};
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (m, cm, types) = tree(VEC, false, &[("dot", "Vec.dot", TargetKind::Method), ("len", "Vec.len", TargetKind::Getter)]);
    let (module, _) = build(&m, &cm, &types);
    let find = |module: &tsundere_core::Module, op: Op| -> (usize, usize) {
        for (f, p) in module.protos().iter().enumerate() {
            let mut pc = 0;
            while pc < p.code.len() {
                let o = opcode::op_of(p.code[pc]);
                if o == op {
                    return (f, pc);
                }
                pc += opcode::len(o);
            }
        }
        panic!("no {op:?}");
    };
    let nprotos = module.protos().len() as u32;
    // (the guard, the word, its new value, why)
    let changes: Vec<(Op, usize, Box<dyn Fn(u32, u32) -> u32>, &str)> = vec![
        (Op::GuardFn, 1, Box::new(move |_, _| nprotos), "past the module's"),
        (Op::GuardFn, 2, Box::new(|w, _| w.wrapping_add(1_000_000)), "which is no instruction"),
        (Op::GuardFn, 0, Box::new(|w, nregs| (w & !0xff00) | (nregs + 1) << 8), "past the"),
        (Op::GuardGetter, 7, Box::new(move |_, _| nprotos + 3), "past the module's"),
        (Op::GuardGetter, 8, Box::new(|w, _| w.wrapping_sub(1_000_000)), "which is no instruction"),
        (Op::GuardGetter, 3, Box::new(|_, _| 0x1234), "not empty at load"),
        (Op::GuardGetter, 1, Box::new(|_, _| u32::MAX - 1), "names nothing"),
    ];
    for (op, word, change, why) in changes {
        let mut module = through_file(&module);
        let (f, pc) = find(&module, op);
        let nregs = module.protos()[f].nregs as u32;
        unsafe {
            let code = &mut module.protos_mut()[f].code;
            code[pc + word] = change(code[pc + word], nregs);
        }
        let _vm = tsundere_core::Vm::new(&tsundere_builtins::REALM);
        match tsundere_core::verify::verify(&module) {
            Ok(()) => panic!("{op:?} word {word}: accepted"),
            Err(e) => assert!(e.to_string().contains(why), "{op:?} word {word}: rejected for another reason: {e} (expected {why:?})"),
        }
    }
    // A guard's register read before it is written on some path.
    let mut module = through_file(&module);
    let (f, pc) = find(&module, Op::GuardFn);
    let nregs = module.protos()[f].nregs as u32;
    unsafe {
        let p = &mut module.protos_mut()[f];
        p.nregs += 1;
        p.code[pc] = (p.code[pc] & !0xff00) | nregs << 8;
        // The returns release every register.
        let mut at = 0;
        while at < p.code.len() {
            let o = opcode::op_of(p.code[at]);
            if matches!(o, Op::Ret | Op::RetUndef) {
                p.code[at] = (p.code[at] & !0x00ff_0000) | (nregs + 1) << 16;
            }
            at += opcode::len(o);
        }
    }
    let _vm = tsundere_core::Vm::new(&tsundere_builtins::REALM);
    let e = tsundere_core::verify::verify(&module).expect_err("a register never written");
    assert!(e.to_string().contains("is read as a value"), "{e}");
}
