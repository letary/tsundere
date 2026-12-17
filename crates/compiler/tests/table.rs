//! The declared types of a bundler's table (`compile_tree`, `check`; `src/compile/table.rs`): a
//! table's type compiles as the annotation it was, one the tree does not bear out is dropped and
//! never an error, the gates are known by their functions, and the check reports what the rules
//! reject at its place in the source. The same for the struct classes a bundler names (deprecated:
//! classes whose listed fields are typed fields that start at zero) and their predictions
//! (`src/compile/structs`).

use std::collections::HashMap;
use std::sync::Mutex;

use swc_common::SourceMap;
use swc_common::sync::Lrc;
use swc_ecma_ast::*;
use swc_ecma_visit::{VisitMut, VisitMutWith};
use tsundere_compiler::{NumType, Signature, TableReport, TypeTable};

// The compiler interns names in the runtime's process-wide state, which is not thread-safe.
static LOCK: Mutex<()> = Mutex::new(());

fn globals() -> Vec<&'static str> {
    tsundere_builtins::REALM.global_names()
}

fn num(t: &TsTypeAnn) -> Option<NumType> {
    let TsType::TsTypeRef(r) = &*t.type_ann else { return None };
    let TsEntityName::Ident(id) = &r.type_name else { return None };
    match id.sym.as_str() {
        "f64" if r.type_params.is_none() => Some(NumType::F64),
        "i32" if r.type_params.is_none() => Some(NumType::I32),
        _ => None,
    }
}

/// What a bundler does before it links: the annotations `f64` / `i32` go to the table, every
/// annotation goes off the tree.
struct Strip(TypeTable);

impl VisitMut for Strip {
    fn visit_mut_binding_ident(&mut self, b: &mut BindingIdent) {
        // `field`: what a bundler says of a local it made of a struct's `f64` field.
        let field = |t: &TsTypeAnn| matches!(&*t.type_ann, TsType::TsTypeRef(r) if matches!(&r.type_name, TsEntityName::Ident(id) if id.sym == "field"));
        if b.type_ann.as_deref().is_some_and(field) {
            b.type_ann = None;
            self.0.field_locals.insert(b.id.span.lo, NumType::F64);
        } else if let Some(t) = b.type_ann.take().as_deref().and_then(num) {
            self.0.bindings.insert(b.id.span.lo, t);
        }
    }
    fn visit_mut_function(&mut self, f: &mut Function) {
        if let Some(t) = f.return_type.take().as_deref().and_then(num) {
            self.0.results.insert(f.span.lo, t);
        }
        f.visit_mut_children_with(self);
    }
    fn visit_mut_arrow_expr(&mut self, a: &mut ArrowExpr) {
        if let Some(t) = a.return_type.take().as_deref().and_then(num) {
            self.0.results.insert(a.span.lo, t);
        }
        a.visit_mut_children_with(self);
    }
}

/// The tree of `src` (a `.ts` file), and the same tree stripped with its table.
fn trees(src: &str) -> (Module, Module, TypeTable, Lrc<SourceMap>) {
    let cm: Lrc<SourceMap> = Default::default();
    let annotated = tsundere_compiler::parse(&cm, src, "/app.ts").unwrap_or_else(|e| panic!("{e}"));
    let mut strip = Strip(TypeTable::default());
    let mut stripped = annotated.clone();
    stripped.visit_mut_with(&mut strip);
    (annotated, stripped, strip.0, cm)
}

fn compile(tree: &Module, cm: &Lrc<SourceMap>, types: &TypeTable) -> Result<(String, TableReport), String> {
    let (m, used) = tsundere_compiler::compile_tree(tree, cm, &globals(), &HashMap::new(), types, &Default::default())?;
    Ok((tsundere_core::dis::module(&m), used))
}

fn entries(t: &TypeTable) -> usize {
    t.bindings.len() + t.results.len()
}

/// A table's types compile as the annotations they were: the same instructions, every entry kept.
#[test]
fn a_table_type_is_an_annotation() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for src in [
        include_str!("../../../bench/typed/mandelbrot.ts"),
        include_str!("../../../bench/typed/intloop.ts"),
        "function f(x: number, a: i32): f64 { const d: f64 = a; return f64(x) * 0.5 + d + i32(x) + 1; }
         function g(a: i32, b: i32): i32 { return i32(i32(a * b) - 7) ^ (a >> 2) & 0xffffffff; }
         let total: f64 = 0;
         for (let i: i32 = 0; i < 10; i++) total = total + f(i, g(i, 3));
         print(total);",
        "function f(n: i32): f64 {
           let x: f64 = 1;
           const twice = () => { x = x * 2; };
           for (let i: i32 = n; i > 0; i--) twice();
           return x;
         }",
        // A module's constants of numbers, folded as their types hold them (`scope::module_const`).
        "const A: i32 = 2, D: f64 = 4, H = 0.5, Z: f64 = -0;
         function f(k: i32, x: f64): f64 { switch (k) { case A: return x * D; case 5: return x + H; } return k === A ? D : Z; }
         print(f(2, 1.5), f(5, 1), f(3, 0));",
    ] {
        let (annotated, stripped, types, cm) = trees(src);
        assert!(entries(&types) > 0);
        let (want, _) = compile(&annotated, &cm, &TypeTable::default()).unwrap_or_else(|e| panic!("{e}"));
        let (got, used) = compile(&stripped, &cm, &types).unwrap_or_else(|e| panic!("{e}"));
        // The instructions: the declared kinds of arrays (`Proto::hints`, a `number[]` parameter's
        // here) are an annotation's this test's table does not carry.
        let code = |d: &str| d.lines().filter(|l| !l.trim_start().starts_with("declared:")).collect::<Vec<_>>().join("\n");
        assert_eq!(code(&got), code(&want), "{src}");
        assert_eq!((used.kept, used.dropped.len()), (entries(&types), 0), "{src}");
        // Without the table the tree is untyped.
        let (untyped, _) = compile(&stripped, &cm, &TypeTable::default()).unwrap();
        assert_ne!(untyped, want);
    }
}

/// A type the tree does not bear out (a flow the rules reject, a shape that cannot be typed) is
/// dropped with what depends on it, never an error; the rest stays typed.
#[test]
fn what_the_tree_does_not_bear_out_is_dropped() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // (the tree, how many entries are dropped, what the first drop says, whether the source's
    // check calls it an error: a flow a typed place converts is none, the check hands the
    // bundler its gate, and the tree that reaches this compile has it written)
    for (src, dropped, why, error) in [
        ("function f(x: number): f64 { return x; } print(f(1));", 1, "/app.ts:1:37: the result is f64, but this value is dynamic", false),
        // A typed function passed on as a value: its signature goes, then the flows that needed it.
        ("function f(x: f64): f64 { return x; } const h = f; let y: f64 = f(2); print(h(1), y);", 3, "only be called directly", true),
        // A chain: `b` is dropped after `a`, in the next compile.
        ("function f(x: number) { const a: f64 = x; const b: f64 = a; return b; } print(f(1));", 2, "this value is dynamic", false),
        ("function f() { var v: f64 = 1; return v; } print(f());", 1, "a `var` cannot be f64 / i32", true),
        ("function f(x: f64): f64 { if (x > 0) return x; } print(f(1));", 1, "can reach its end", true),
        ("function f(x: f64): f64 { return x; } print(f());", 2, "takes 1 arguments", true),
        ("function f(x: number): i32 { let n: i32 = 0; n = n + 1; return n; } print(f(1));", 2, "write i32(a + b)", false),
    ] {
        let (_, stripped, types, cm) = trees(src);
        let (_, used) = compile(&stripped, &cm, &types).unwrap_or_else(|e| panic!("{src}\n{e}"));
        assert_eq!(used.dropped.len(), dropped, "{src}\n{:?}", used.dropped);
        assert_eq!(used.kept, entries(&types) - dropped, "{src}");
        assert!(used.dropped.iter().any(|(_, w)| w.contains(why)), "{src}\n{:?}", used.dropped);
        let c = tsundere_compiler::check(&stripped, &cm, &globals(), &types, &HashMap::new(), &Default::default());
        assert_eq!(!c.errors.is_empty(), error, "{src}\n{:?}", c.errors);
        assert_eq!(c.implied.is_empty(), error, "{src}\n{:?}", c.implied);
    }
    // An i32's step outside the counter proof is the checked instruction: nothing is dropped.
    let (_, stripped, types, cm) = trees("function f(n: i32) { let i: i32 = 0; i++; return i; } print(f(1));");
    let (_, used) = compile(&stripped, &cm, &types).unwrap();
    assert_eq!(used.dropped.len(), 0);
    // What stays typed: the counter, the sum and the result, not the one fed a dynamic value.
    let src = "function f(n: i32): f64 {
                 let s: f64 = 0;
                 for (let i: i32 = 0; i < n; i++) s = s + i;
                 const r: f64 = JSON.parse('1');
                 return s;
               }
               print(f(10));";
    let (_, stripped, types, cm) = trees(src);
    let (got, used) = compile(&stripped, &cm, &types).unwrap();
    assert_eq!((used.kept, used.dropped.len()), (4, 1));
    // The same instructions as the source without that one annotation, compiled strictly.
    let (annotated, _, _, cm) = trees(&src.replace("const r: f64", "const r"));
    let (want, _) = compile(&annotated, &cm, &TypeTable::default()).unwrap();
    assert_eq!(got, want);
}

/// The table's gates: a call of the function it names converts as the gate does (no call),
/// whatever the function is called, when the declaration is the gate's form; any other is an
/// ordinary function, and a typed place it feeds is dropped.
#[test]
fn the_gates_of_a_table() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let src = "function a(x: number) { return +x; }
               function b(x: number) { return 0 | x; }
               function c(x: number) { return -x; }
               function f(v: number): f64 { const y: f64 = a(v); const n: i32 = b(v); return y + n; }
               function g(v: number): f64 { const z: f64 = c(v); return z; }
               print(f('2.5'), g(1));";
    let (_, stripped, mut types, cm) = trees(src);
    let lo = |name: &str| {
        stripped.body.iter().find_map(|i| match i {
            ModuleItem::Stmt(Stmt::Decl(Decl::Fn(f))) if f.ident.sym == name => Some(f.function.span.lo),
            _ => None,
        })
    };
    let (_, without) = compile(&stripped, &cm, &types).unwrap();
    assert_eq!(without.gates, 0);
    assert!(without.dropped.len() >= 2, "{:?}", without.dropped);
    types.gates.insert(lo("a").unwrap(), NumType::F64);
    types.gates.insert(lo("b").unwrap(), NumType::I32);
    types.gates.insert(lo("c").unwrap(), NumType::F64);
    let (dis, with) = compile(&stripped, &cm, &types).unwrap();
    assert_eq!(with.gates, 2);
    // `f` keeps its result, `y` and `n`; `g` loses `z` and its result.
    assert_eq!(with.dropped.len(), 2, "{:?}", with.dropped);
    let f = dis.split("fn #").find(|f| f.split_whitespace().nth(1) == Some("f")).unwrap();
    assert!(f.contains("ToF64") && f.contains("ToI32") && !f.contains("Call"), "{f}");
    // A gate called with another number of arguments is a call.
    let (_, stripped, mut types, cm) = trees("function a(x: number) { return +x; } function f(v: number): f64 { const y: f64 = a(v, 1); return y; } print(f(1));");
    types.gates.insert(stripped.body.iter().find_map(|i| match i {
        ModuleItem::Stmt(Stmt::Decl(Decl::Fn(f))) if f.ident.sym == "a" => Some(f.function.span.lo),
        _ => None,
    }).unwrap(), NumType::F64);
    let (_, used) = compile(&stripped, &cm, &types).unwrap();
    assert_eq!((used.gates, used.dropped.len()), (1, 2));
}

/// What a module leaves uncaught (its last statement throws its results as a string).
fn run(tree: &Module, cm: &Lrc<SourceMap>, types: &TypeTable) -> String {
    let (m, _) = tsundere_compiler::compile_tree(tree, cm, &globals(), &HashMap::new(), types, &Default::default()).unwrap_or_else(|e| panic!("{e}"));
    let mut vm = tsundere_core::Vm::new(&tsundere_builtins::REALM);
    vm.run_module(m).unwrap_err()
}

/// The typed bytecode of a tree gives what its untyped bytecode gives: the gates are the SDK's
/// functions, which convert what is not a number (`+x`, `x | 0`), and so do the instructions.
#[test]
fn a_typed_tree_runs_as_its_untyped_text() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let src = "function f64(x: number): number { return +x; }
               function i32(x: number): number { return x | 0; }
               function mandel(size: i32, maxIter: i32): f64 {
                 let total: f64 = 0;
                 for (let py: i32 = 0; py < size; py++) {
                   const y0: f64 = (py / size) * 2.0 - 1.0;
                   for (let px: i32 = 0; px < size; px++) {
                     const x0: f64 = (px / size) * 3.5 - 2.5;
                     let x: f64 = 0.0;
                     let y: f64 = 0.0;
                     let i: i32 = 0;
                     while (i < maxIter && x * x + y * y <= 4.0) {
                       const xt: f64 = x * x - y * y + x0;
                       y = 2.0 * x * y + y0;
                       x = xt;
                       i++;
                     }
                     total += i;
                   }
                 }
                 return total;
               }
               function mix(n: i32, v: number): i32 {
                 let s: i32 = i32(v);
                 for (let i: i32 = 0; i < n; i++) s = i32(s * 31 + (i ^ (i >> 3))) & 0xffffff;
                 return s;
               }
               function half(x: number): f64 { const h: f64 = f64(x) / 2; return h; }
               const valued = { valueOf() { return 7; } };
               const out = [mandel(40, 50), mix(1000, '12.7'), mix(10, valued), half('8'), half(null), half(true),
                            half(undefined), half(-0), 1 / half(-0), half(valued), half(2147483647), mix(3, 4294967297)];
               throw out.join(' ');";
    let (_, stripped, mut types, cm) = trees(src);
    for item in &stripped.body {
        if let ModuleItem::Stmt(Stmt::Decl(Decl::Fn(f))) = item {
            match f.ident.sym.as_str() {
                "f64" => _ = types.gates.insert(f.function.span.lo, NumType::F64),
                "i32" => _ = types.gates.insert(f.function.span.lo, NumType::I32),
                _ => {}
            }
        }
    }
    let (_, used) = tsundere_compiler::compile_tree(&stripped, &cm, &globals(), &HashMap::new(), &types, &Default::default()).unwrap();
    assert_eq!((used.kept, used.gates, used.dropped.len()), (entries(&types), 2, 0));
    let typed = run(&stripped, &cm, &types);
    assert_eq!(typed, run(&stripped, &cm, &TypeTable::default()));
    // node's.
    assert_eq!(typed, "24247 2634000 1510250 4 0 0.5 NaN 0 -Infinity 3.5 1073741823.5 29824");
}

/// The check: a module as a bundler parsed it, its imports and exports taken for what they bind,
/// a typed import by its signature; every error of the rules is reported at its place, and an
/// error of another kind is not.
#[test]
fn the_check_reports_what_the_rules_reject() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let src = "import { mandel, other } from \"./m\";\n\
               export function scale(x: f64): f64 { return x * 2; }\n\
               export const bad: f64 = other(1);\n\
               let ok: f64 = mandel(1.5) + scale(2);\n\
               mandel(\"a\");\n\
               const h = mandel;\n\
               export default function twice(n: i32): i32 { return i32(n * 2); }\n\
               let fine: i32 = twice(3);\n";
    let (_, stripped, types, cm) = trees(src);
    let mut imports = HashMap::new();
    imports.insert("mandel".to_string(), Signature { params: vec![Some(NumType::F64)], result: Some(NumType::F64) });
    let errors = tsundere_compiler::check(&stripped, &cm, &globals(), &types, &imports, &Default::default()).errors;
    assert_eq!(errors.len(), 2, "{errors:#?}");
    assert!(errors[0].starts_with("/app.ts:5:8: argument 1 of `mandel` is f64"), "{errors:#?}");
    assert!(errors[1].starts_with("/app.ts:6:11: `mandel` has typed parameters or a typed result"), "{errors:#?}");
    // `bad` takes a dynamic value: no error, the conversion its type implies, at the value.
    let pos = |at: swc_common::BytePos| { let l = cm.lookup_char_pos(at); (l.line, l.col_display + 1) };
    let implied = tsundere_compiler::check(&stripped, &cm, &globals(), &types, &imports, &Default::default()).implied;
    assert_eq!(implied.iter().map(|i| (pos(i.lo), pos(i.hi), i.ty, i.compound)).collect::<Vec<_>>(), [((3, 25), (3, 33), NumType::F64, false)], "{implied:#?}");
    // Without the import's signature, its result is dynamic: `ok`'s value is converted too.
    let implied = tsundere_compiler::check(&stripped, &cm, &globals(), &types, &HashMap::new(), &Default::default()).implied;
    assert!(implied.iter().any(|i| pos(i.lo) == (4, 15)), "{implied:#?}");
    // A module that keeps the rules has no errors; one the compiler cannot compile for another
    // reason reports none of that.
    for src in ["export function f(a: i32): f64 { return a / 2; }\nlet x: f64 = f(3);\n", "label: { break label; }\nexport class A { static { this.x = 1; } }\n"] {
        let (_, stripped, types, cm) = trees(src);
        assert_eq!(tsundere_compiler::check(&stripped, &cm, &globals(), &types, &HashMap::new(), &Default::default()).errors, Vec::<String>::new(), "{src}");
    }
    let (_, stripped, types, cm) = trees("function dec(c) { return c; }\n@dec class A {}\nlet x: f64 = o;\n");
    assert_eq!(tsundere_compiler::check(&stripped, &cm, &globals(), &types, &HashMap::new(), &Default::default()).errors, Vec::<String>::new());
}

/// What a bundler does with typed classes before it links (chisel's `structs.rs`, for one
/// module): a class with fields declared `f64` / `i32` goes to the table with those fields
/// (`field_types`), a binding or a result declared with it (or with an alias of a union that has
/// it) to the hints as its instance (`Hint::Class`); the annotations and the `implements` go off
/// the tree, the initialisers stay.
fn strip_classes(tree: &mut Module, types: &mut TypeTable) {
    use std::collections::HashSet;
    use swc_ecma_visit::{Visit, VisitWith};
    struct Find(Vec<(String, swc_common::BytePos, Vec<(String, NumType)>)>, HashMap<String, Vec<String>>);
    impl Visit for Find {
        fn visit_class_decl(&mut self, d: &ClassDecl) {
            let fields: Vec<(String, NumType)> = d
                .class
                .body
                .iter()
                .filter_map(|m| match m {
                    ClassMember::ClassProp(p) if !p.is_static => match &p.key {
                        PropName::Ident(n) => Some((n.sym.to_string(), p.type_ann.as_deref().and_then(num)?)),
                        _ => None,
                    },
                    _ => None,
                })
                .collect();
            if !fields.is_empty() {
                self.0.push((d.ident.sym.to_string(), d.class.span.lo, fields));
            }
        }
        fn visit_ts_type_alias_decl(&mut self, a: &TsTypeAliasDecl) {
            let mut names = Vec::new();
            if let TsType::TsUnionOrIntersectionType(TsUnionOrIntersectionType::TsUnionType(u)) = &*a.type_ann {
                for t in &u.types {
                    if let TsType::TsTypeRef(r) = &**t
                        && let TsEntityName::Ident(id) = &r.type_name
                    {
                        names.push(id.sym.to_string());
                    }
                }
            }
            self.1.insert(a.id.sym.to_string(), names);
        }
    }
    let mut f = Find(Vec::new(), HashMap::new());
    tree.visit_with(&mut f);
    let class_of = |t: &TsTypeAnn| -> Option<swc_common::BytePos> {
        let TsType::TsTypeRef(r) = &*t.type_ann else { return None };
        let TsEntityName::Ident(id) = &r.type_name else { return None };
        let names: HashSet<String> = match f.1.get(id.sym.as_str()) {
            Some(members) => members.iter().cloned().collect(),
            None => [id.sym.to_string()].into(),
        };
        let found: Vec<_> = f.0.iter().filter(|(n, _, _)| names.contains(n)).collect();
        (found.len() == 1).then(|| found[0].1)
    };
    struct Strip<'a, F: Fn(&TsTypeAnn) -> Option<swc_common::BytePos>>(&'a mut TypeTable, F);
    impl<F: Fn(&TsTypeAnn) -> Option<swc_common::BytePos>> VisitMut for Strip<'_, F> {
        fn visit_mut_binding_ident(&mut self, b: &mut BindingIdent) {
            let t = b.type_ann.take();
            if let Some(c) = t.as_deref().and_then(&self.1) {
                self.0.hints.insert(b.id.span.lo, tsundere_compiler::Hint::Class(c));
            } else if t.as_deref().is_some_and(number) {
                self.0.hints.insert(b.id.span.lo, tsundere_compiler::Hint::Number);
            }
        }
        fn visit_mut_function(&mut self, f: &mut Function) {
            let t = f.return_type.take();
            if let Some(c) = t.as_deref().and_then(&self.1) {
                self.0.result_hints.insert(f.span.lo, tsundere_compiler::Hint::Class(c));
            } else if t.as_deref().is_some_and(number) {
                self.0.result_hints.insert(f.span.lo, tsundere_compiler::Hint::Number);
            }
            f.visit_mut_children_with(self);
        }
        fn visit_mut_arrow_expr(&mut self, a: &mut ArrowExpr) {
            if a.return_type.take().as_deref().is_some_and(number) {
                self.0.result_hints.insert(a.span.lo, tsundere_compiler::Hint::Number);
            }
            a.visit_mut_children_with(self);
        }
        fn visit_mut_class(&mut self, c: &mut Class) {
            c.implements.clear();
            for m in &mut c.body {
                if let ClassMember::ClassProp(p) = m {
                    p.type_ann = None;
                }
            }
            c.visit_mut_children_with(self);
        }
    }
    for (_, at, fields) in &f.0 {
        types.field_types.insert(*at, fields.clone());
    }
    tree.visit_mut_with(&mut Strip(types, class_of));
}

/// `number`: a bundler hands a place declared so over as a hint (`Hint::Number`).
fn number(t: &TsTypeAnn) -> bool {
    matches!(&*t.type_ann, TsType::TsKeywordType(k) if k.kind == TsKeywordTypeKind::TsNumberKeyword)
}

/// The SDK's style of vector math: a class with typed fields that says `implements Struct` (which
/// is no concern of the engine's), its helper and a union alias.
const VECTORS: &str = "type Vec3Like = Vec3 | readonly [number, number, number] | number[];
     const cx = (v: any): number => v.x ?? v[0];
     const cy = (v: any): number => v.y ?? v[1];
     class Vec3 implements Struct {
       x: f64 = 0;
       y: f64 = 0;
       n: i32 = 0;
       constructor(x = 0, y = 0) { this.x = x; this.y = y; }
       add(v: Vec3Like): Vec3 { return new Vec3(this.x + cx(v), this.y + cy(v)); }
       dot(v: Vec3Like): number { return this.x * cx(v) + this.y * cy(v); }
       grow(v: Vec3, k: number): Vec3 { this.x += v.x * 2; this.n |= 3; this.y = k; return this; }
     }
     function len(v: Vec3): number { return Math.sqrt(v.dot(v)); }
     const a = new Vec3(1, 2), b = new Vec3(3, 4);
     const c = a.add(b).add([1, 1]);
     const odd: any = { x: '5', y: 1, n: 2.5 };
     const out = [c.x, c.y, a.dot(b), a.dot([2, 2]), len(c), a.add(odd).x, Vec3.prototype.dot.call(odd, b), a.grow(b, 7).x, a.n, a.y];
     try { (a as any).w = 1; out.push('added'); } catch (e) { out.push(e instanceof TypeError); }
     (a as any).x = '9';
     out.push(a.x, typeof a.x);
     throw out.join(' ');";

/// A bundler's table of a class with typed fields (`field_types`, the class hints) compiles as the
/// class's annotations do: the same instructions, every hint taken, guarded reads and writes made.
#[test]
fn a_typed_class_table_is_its_annotations() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let cm: Lrc<SourceMap> = Default::default();
    let annotated = tsundere_compiler::parse(&cm, VECTORS, "/app.ts").unwrap_or_else(|e| panic!("{e}"));
    let mut stripped = tsundere_compiler::parse(&cm, VECTORS, "/tree.ts").unwrap_or_else(|e| panic!("{e}"));
    let mut types = TypeTable::default();
    strip_classes(&mut stripped, &mut types);
    let classes = types.hints.values().chain(types.result_hints.values()).filter(|h| matches!(h, tsundere_compiler::Hint::Class(_))).count();
    assert_eq!((types.field_types.len(), classes), (1, 6));
    let (want, _) = compile(&annotated, &cm, &TypeTable::default()).unwrap_or_else(|e| panic!("{e}"));
    let (got, used) = compile(&stripped, &cm, &types).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(got, want);
    assert!(used.hints >= 7 && used.dropped.is_empty(), "{used:?}");
    assert!(used.field_reads >= 8 && used.folded_reads >= 4 && used.field_writes >= 1, "{used:?}");
    // Without the table the tree is the classes' ordinary code.
    let (untyped, _) = compile(&stripped, &cm, &TypeTable::default()).unwrap();
    assert!(!untyped.contains("GetFieldF") && got.contains("GetFieldF") && got.contains("SetFieldF") && got.contains("InitFields"));
}

/// The tree runs as its untyped text but for what goes around TypeScript (a field given a string
/// becomes a number while the instance keeps its layout); a field the table does not type is an
/// ordinary one, never an error.
#[test]
fn a_typed_class_tree_runs_as_its_untyped_text() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let cm: Lrc<SourceMap> = Default::default();
    let mut tree = tsundere_compiler::parse(&cm, VECTORS, "/app.ts").unwrap_or_else(|e| panic!("{e}"));
    let mut types = TypeTable::default();
    strip_classes(&mut tree, &mut types);
    let typed = run(&tree, &cm, &types);
    let untyped = run(&tree, &cm, &TypeTable::default());
    // node's, for the untyped text; the sum with `odd` differs by design, whose `x` is a string
    // where the class declares a number: arithmetic on typed fields reads them as numbers (6,
    // where the text joins "15"). A property added is the instance's (it then left its layout,
    // so the string stored after it is kept), as in JS.
    assert_eq!(untyped, "5 7 11 6 8.602325267042627 15 19 7 3 7 added 9 string");
    assert_eq!(typed, "5 7 11 6 8.602325267042627 6 19 7 3 7 added 9 string");
    // A field the table does not type: an ordinary field of the class, the others typed.
    let at = *types.field_types.keys().next().unwrap();
    types.field_types.get_mut(&at).unwrap().retain(|(n, _)| n != "n");
    let (m, used) = tsundere_compiler::compile_tree(&tree, &cm, &globals(), &HashMap::new(), &types, &Default::default()).unwrap_or_else(|e| panic!("{e}"));
    assert!(used.dropped.is_empty(), "{used:?}");
    let mut vm = tsundere_core::Vm::new(&tsundere_builtins::REALM);
    assert_eq!(vm.run_module(m).unwrap_err(), typed);
}

/// What a bundler makes of `f64[]` / `i32[]` and of a typed array's class on a binding or a
/// result: a hint of the table (`TypeTable::hints`, `result_hints`), the annotation stripped.
struct StripHints(TypeTable);

fn hint(t: &TsTypeAnn) -> Option<tsundere_compiler::Hint> {
    match &*t.type_ann {
        TsType::TsArrayType(a) => {
            let TsType::TsTypeRef(r) = &*a.elem_type else { return None };
            let TsEntityName::Ident(id) = &r.type_name else { return None };
            match id.sym.as_str() {
                "f64" => Some(tsundere_compiler::Hint::DenseArray(NumType::F64)),
                "i32" => Some(tsundere_compiler::Hint::DenseArray(NumType::I32)),
                _ => None,
            }
        }
        TsType::TsTypeRef(r) => {
            let TsEntityName::Ident(id) = &r.type_name else { return None };
            tsundere_compiler::TypedArray::of_name(id.sym.as_str()).map(tsundere_compiler::Hint::TypedArray)
        }
        _ => None,
    }
}

impl VisitMut for StripHints {
    fn visit_mut_binding_ident(&mut self, b: &mut BindingIdent) {
        let Some(t) = b.type_ann.take() else { return };
        if let Some(n) = num(&t) {
            self.0.bindings.insert(b.id.span.lo, n);
        } else if let Some(h) = hint(&t) {
            self.0.hints.insert(b.id.span.lo, h);
        }
    }
    fn visit_mut_function(&mut self, f: &mut Function) {
        if let Some(t) = f.return_type.take() {
            if let Some(n) = num(&t) {
                self.0.results.insert(f.span.lo, n);
            } else if let Some(h) = hint(&t) {
                self.0.result_hints.insert(f.span.lo, h);
            }
        }
        f.visit_mut_children_with(self);
    }
}

const DENSE: &str = "function sum(a: f64[], n: i32): f64 {
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) s = s + f64(a[i] * 2);
  return s;
}
function grey(p: Uint8ClampedArray, n: i32): void {
  for (let i: i32 = 0; i < n; i++) p[i] = p[i] * 0.5;
}
function make(n: number): f64[] { return new Array(n); }
const a: f64[] = [1, 2, 3];
const z = make(2);
const raw: any = ['4', 5];
const b: i32[] = raw;
const img = new Uint8ClampedArray([200, 101, 7]);
grey(img, 3);
throw [sum(a, 3), sum([1, 2] as any, 2), JSON.stringify(z), JSON.stringify(b), Array.from(img).join()].join(' ');
";

/// A dense array's or a typed array's hint from the table compiles as the annotation it was:
/// the same instructions (guarded element reads and writes, the stores that convert), each entry
/// taken; without the table the tree is ordinary code.
#[test]
fn a_dense_hint_is_an_annotation() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let cm: Lrc<SourceMap> = Default::default();
    let annotated = tsundere_compiler::parse(&cm, DENSE, "/app.ts").unwrap_or_else(|e| panic!("{e}"));
    let mut stripped = annotated.clone();
    let mut strip = StripHints(TypeTable::default());
    stripped.visit_mut_with(&mut strip);
    let types = strip.0;
    assert_eq!((types.hints.len(), types.result_hints.len()), (4, 1));
    let (want, _) = compile(&annotated, &cm, &TypeTable::default()).unwrap_or_else(|e| panic!("{e}"));
    let (got, used) = compile(&stripped, &cm, &types).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(got, want);
    assert_eq!((used.hints, used.dense_stores, used.dropped.len()), (5, 3, 0), "{used:?}");
    assert!(used.element_reads >= 2 && used.element_writes >= 1, "{used:?}");
    for op in ["GetElemF", "GetTypedF", "SetTypedF", "ToDense"] {
        assert!(got.contains(op), "{op}");
    }
    let typed = run(&stripped, &cm, &types);
    let untyped = run(&stripped, &cm, &TypeTable::default());
    // node's, for the untyped text; the dense arrays' differ by design (zeros, numbers).
    assert_eq!(untyped, "12 6 [null,null] [\"4\",5] 100,50,4");
    assert_eq!(typed, "12 6 [0,0] [4,5] 100,50,4");
}

/// What a bundler does with an ordinary class's fields before it links: a field declared `f64` /
/// `i32` and not optional goes to the table's `field_types`, one declared `number` (or optional) to
/// its `field_hints`; the annotations and the `?` go off the tree.
struct StripFields(TypeTable);

impl VisitMut for StripFields {
    fn visit_mut_class(&mut self, c: &mut Class) {
        let (mut types, mut hints) = (Vec::new(), Vec::new());
        for m in &mut c.body {
            let ClassMember::ClassProp(p) = m else { continue };
            if let (false, PropName::Ident(id), Some(t)) = (p.is_static, &p.key, p.type_ann.as_deref()) {
                let name = id.sym.to_string();
                match num(t) {
                    Some(n) if !p.is_optional => types.push((name, n)),
                    Some(_) => hints.push((name, tsundere_compiler::Hint::Number)),
                    None if number(t) => hints.push((name, tsundere_compiler::Hint::Number)),
                    None => {}
                }
            }
            p.type_ann = None;
            p.is_optional = false;
        }
        if !types.is_empty() {
            self.0.field_types.insert(c.span.lo, types);
        }
        if !hints.is_empty() {
            self.0.field_hints.insert(c.span.lo, hints);
        }
        c.visit_mut_children_with(self);
    }
}

/// The tree of `src`, and the same tree stripped with its table, its classes' fields included.
fn field_trees(src: &str) -> (Module, Module, TypeTable, Lrc<SourceMap>) {
    let (annotated, mut stripped, types, cm) = trees(src);
    let mut strip = StripFields(types);
    stripped.visit_mut_with(&mut strip);
    (annotated, stripped, strip.0, cm)
}

const BODIES: &str = "class Body {
  x: f64 = 0
  y: f64 = 0
  n: i32 = 1
  hp: number = 10
  name = 'b'
  constructor(x, y) { this.x = x; this.y = y }
  len2() { return this.x * this.x + this.y * this.y + this.hp }
  step(dt: f64): void { this.x = this.x + dt * 2; this.n = this.n + 1 }
}
class Body3 extends Body {
  z: f64 = 0.5
  len3() { return this.len2() + this.z * this.z + this.n }
}
const b = new Body3(3, 4)
for (let i = 0; i < 3; i++) b.step(0.25)
// (Read out of an array: no prediction of `odd` in the tree either, where `any` is gone.)
const odd: any = [new Body(1, 2)][0]
odd.x = '5'
throw [b.len3(), b.x, b.n, odd.x, typeof odd.x, odd.len2()].join(' ');
";

/// An ordinary class's typed fields from the table (`TypeTable::field_types`) compile as the
/// annotations they were: the same instructions (the layouts' kinds, the guarded reads and
/// writes), nothing dropped; and the tree runs as its annotated source does.
#[test]
fn a_typed_field_table_is_its_annotations() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (annotated, stripped, types, cm) = field_trees(BODIES);
    assert_eq!((types.field_types.len(), types.field_hints.len()), (2, 1));
    let (want, _) = compile(&annotated, &cm, &TypeTable::default()).unwrap_or_else(|e| panic!("{e}"));
    let (got, used) = compile(&stripped, &cm, &types).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(got, want);
    assert!(used.dropped.is_empty(), "{used:?}");
    assert!(got.contains("layout {x: F64, y: F64, n: I32, hp, name}") && got.contains("layout {z: F64}"), "{got}");
    assert!(got.contains("GetFieldNF") && got.contains("SetFieldF") && got.contains("SetFieldW"), "{got}");
    // Without the table the tree is the classes' ordinary code.
    let (untyped, _) = compile(&stripped, &cm, &TypeTable::default()).unwrap();
    assert!(!untyped.contains("GetFieldNF") && !untyped.contains("layout {"), "{untyped}");
    // node's for the untyped text; the typed tree converts the string stored into `x` (by design).
    assert_eq!(run(&stripped, &cm, &TypeTable::default()), "50.5 4.5 4 5 string 39");
    assert_eq!(run(&stripped, &cm, &types), "50.5 4.5 4 5 number 39");
    assert_eq!(run(&stripped, &cm, &types), run(&annotated, &cm, &TypeTable::default()));
}

/// A typed field that breaks its rules (no initialiser, optional) is a hint in a bundler's tree,
/// never an error or a dropped entry: the class's other typed fields keep theirs. The check, and a
/// strict compile of the source, report each at its place.
#[test]
fn a_typed_field_without_its_rules_is_a_hint() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let src = "class P {
  x: f64 = 1
  y: f64
  r?: i32 = 2
  constructor(y) { this.y = y }
  sum() { return this.x + this.y + (this.r ?? 0) }
}
const p: any = new P(3)
const out = [p.sum()]
p.y = 'a'
p.x = '4'
out.push(p.y, typeof p.x)
throw out.join(' ');
";
    let (annotated, stripped, types, cm) = field_trees(src);
    // The bundler lists `x` and `y` (not the optional `r`).
    assert_eq!(types.field_types.values().next().map(|f| f.len()), Some(2));
    let (dis, used) = compile(&stripped, &cm, &types).unwrap_or_else(|e| panic!("{e}"));
    assert!(used.dropped.is_empty(), "{used:?}");
    assert!(dis.contains("layout {x: F64, y, r}"), "{dis}");
    // `y` holds the string stored into it, `x` converts.
    assert_eq!(run(&stripped, &cm, &types), "6 a number");
    let check = tsundere_compiler::check(&stripped, &cm, &globals(), &types, &HashMap::new(), &Default::default()).errors;
    assert_eq!(check.len(), 1, "{check:#?}");
    assert!(check[0].starts_with("/app.ts:3:3: the field `y` is declared f64: a typed field has an initialiser"), "{check:#?}");
    let check = tsundere_compiler::check(&annotated, &cm, &globals(), &TypeTable::default(), &HashMap::new(), &Default::default()).errors;
    assert_eq!(check.len(), 2, "{check:#?}");
    assert!(check[1].starts_with("/app.ts:4:3: the field `r` is declared i32: a typed field cannot be optional"), "{check:#?}");
    let e = compile(&annotated, &cm, &TypeTable::default()).unwrap_err();
    assert!(e.contains("/app.ts:3:3: the field `y` is declared f64: a typed field has an initialiser"), "{e}");
}

/// A local a bundler made of a struct's `f64` field (`TypeTable::field_locals`) is typed, whatever
/// flows into it: a typed value as it is, any other converted where it is written, as the field's
/// write converted it. No entry is dropped and nothing is refused.
#[test]
fn a_field_written_out_as_a_local_is_typed_and_its_writes_convert() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let src = "function f(p: any, k: f64): f64 {
  const ax: field = 0, ay: field = p.x
  let bx: field
  if (k > 0) bx = p.y; else bx = ax * 2
  bx += p.z
  bx *= k
  return ax + ay * k + bx
}
";
    let (_, stripped, types, cm) = trees(src);
    assert_eq!(types.field_locals.len(), 3);
    let (dis, report) = compile(&stripped, &cm, &types).unwrap();
    assert!(report.dropped.is_empty(), "{:?}", report.dropped);
    let f: String = dis.lines().skip_while(|l| !l.contains(" f ")).take_while(|l| !l.contains("<main>")).collect::<Vec<_>>().join("
");
    let count = |op: &str| f.lines().filter(|l| l.split_whitespace().nth(1) == Some(op)).count();
    // `ay = p.x`, `bx = p.y` and `bx += p.z` (a generic sum first) convert; the arithmetic of the
    // locals is typed, an integer literal a double.
    assert_eq!(count("ToF64"), 3, "{f}");
    assert_eq!(count("Add"), 1, "{f}");
    assert!(count("MulF") + count("MulKF") >= 3 && count("AddF") >= 2 && count("Mul") == 0, "{f}");
    // Without the entries the same tree is generic code.
    let (plain, _) = compile(&stripped, &cm, &TypeTable::default()).unwrap();
    assert!(plain.contains(" Mul ") || plain.contains("MulK "), "{plain}");
}

/// What a bundler does with object types before it links: a binding, a parameter, a result or a
/// class's field declared with an object type goes to the table as its hint (`Hint::Object`), each
/// property declared `f64` / `i32` and not optional as `Hint::Typed`, one declared `number` (or an
/// optional one) as `Hint::Number`; the annotations go off the tree.
struct StripObjects(TypeTable);

fn object_hint(t: &TsType) -> Option<tsundere_compiler::Hint> {
    let TsType::TsTypeLit(l) = t else { return None };
    let props: Vec<(String, tsundere_compiler::Hint)> = l
        .members
        .iter()
        .filter_map(|m| {
            let TsTypeElement::TsPropertySignature(p) = m else { return None };
            let Expr::Ident(id) = &*p.key else { return None };
            let t = p.type_ann.as_deref()?;
            let h = match num(t) {
                Some(k) if !p.optional => tsundere_compiler::Hint::Typed(k),
                Some(_) => tsundere_compiler::Hint::Number,
                None if number(t) => tsundere_compiler::Hint::Number,
                None => object_hint(&t.type_ann)?,
            };
            Some((id.sym.to_string(), h))
        })
        .collect();
    (!props.is_empty()).then_some(tsundere_compiler::Hint::Object(props))
}

impl VisitMut for StripObjects {
    fn visit_mut_binding_ident(&mut self, b: &mut BindingIdent) {
        let Some(t) = b.type_ann.take() else { return };
        if let Some(n) = num(&t) {
            self.0.bindings.insert(b.id.span.lo, n);
        } else if let Some(h) = object_hint(&t.type_ann) {
            self.0.hints.insert(b.id.span.lo, h);
        }
    }
    fn visit_mut_function(&mut self, f: &mut Function) {
        if let Some(t) = f.return_type.take() {
            if let Some(n) = num(&t) {
                self.0.results.insert(f.span.lo, n);
            } else if let Some(h) = object_hint(&t.type_ann) {
                self.0.result_hints.insert(f.span.lo, h);
            }
        }
        f.visit_mut_children_with(self);
    }
    fn visit_mut_arrow_expr(&mut self, a: &mut ArrowExpr) {
        if let Some(h) = a.return_type.take().and_then(|t| object_hint(&t.type_ann)) {
            self.0.result_hints.insert(a.span.lo, h);
        }
        a.visit_mut_children_with(self);
    }
    fn visit_mut_class(&mut self, c: &mut Class) {
        let mut hints = Vec::new();
        for m in &mut c.body {
            let ClassMember::ClassProp(p) = m else { continue };
            if let (PropName::Ident(id), Some(h)) = (&p.key, p.type_ann.as_deref().and_then(|t| object_hint(&t.type_ann))) {
                hints.push((id.sym.to_string(), h));
            }
            p.type_ann = None;
        }
        if !hints.is_empty() {
            self.0.field_hints.insert(c.span.lo, hints);
        }
        c.visit_mut_children_with(self);
    }
}

/// The tree of `src`, and the same tree stripped with its table, its object types included.
fn object_trees(src: &str) -> (Module, Module, TypeTable, Lrc<SourceMap>) {
    let cm: Lrc<SourceMap> = Default::default();
    let annotated = tsundere_compiler::parse(&cm, src, "/app.ts").unwrap_or_else(|e| panic!("{e}"));
    let mut strip = StripObjects(TypeTable::default());
    let mut stripped = annotated.clone();
    stripped.visit_mut_with(&mut strip);
    (annotated, stripped, strip.0, cm)
}

/// An object type's typed properties from the table (`Hint::Typed` in a `Hint::Object`) make its
/// literals as the annotations did: the same instructions (the literals' typed layouts, the
/// guarded reads and writes of the places declared with the type), nothing dropped; and the tree
/// runs as its annotated source does.
#[test]
fn an_object_type_table_makes_its_literals_typed() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let src = "function len(v: { x: f64; y: f64 }): number { return v.x * v.x + v.y * v.y }
function make(k: number): { pos: { x: f64; y: f64 }; n: i32; tag: string } {
  return { pos: { x: k, y: k + 1 }, n: k * 2, tag: 't' }
}
const at = (x: number): { x: f64; y: f64 } => ({ y: x, x })
const a: { x: f64; y: f64; w: number } = { x: 3, y: '4' as any, w: 1 }
const m = make(1.5)
class Holder { at: { x: f64; y: f64 } = { x: 1, y: 2 } }
const h = new Holder()
const odd: any = a
odd.y = '5'
const loose: any = m
loose.n = '7.5'
throw [len(a), a.y, typeof a.y, JSON.stringify(m), m.n, len(m.pos), len(h.at), typeof h.at.x, len(at(2))].join(' ');
";
    let (annotated, stripped, types, cm) = object_trees(src);
    assert_eq!((types.hints.len(), types.result_hints.len(), types.field_hints.len()), (2, 2, 1));
    let (want, _) = compile(&annotated, &cm, &TypeTable::default()).unwrap_or_else(|e| panic!("{e}"));
    let (got, used) = compile(&stripped, &cm, &types).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(got, want);
    assert!(used.dropped.is_empty(), "{used:?}");
    for typed in ["typed {x: F64, y: F64, w}", "typed {pos, n: I32, tag}", "typed {x: F64, y: F64}", "typed {y: F64, x: F64}"] {
        assert!(got.contains(typed), "{typed}: {got}");
    }
    assert!(got.contains("GetFieldNF"), "{got}");
    // Without the table the tree's literals are ordinary ones.
    let (untyped, _) = compile(&stripped, &cm, &TypeTable::default()).unwrap();
    assert!(!untyped.contains("typed {") && !untyped.contains("GetFieldNF"), "{untyped}");
    // node's for the untyped text; the typed tree converts what is stored into a typed property
    // (by design).
    assert_eq!(run(&stripped, &cm, &TypeTable::default()), "34 5 string {\"pos\":{\"x\":1.5,\"y\":2.5},\"n\":\"7.5\",\"tag\":\"t\"} 7.5 8.5 5 number 8");
    assert_eq!(run(&stripped, &cm, &types), "34 5 number {\"pos\":{\"x\":1.5,\"y\":2.5},\"n\":7,\"tag\":\"t\"} 7 8.5 5 number 8");
    assert_eq!(run(&stripped, &cm, &types), run(&annotated, &cm, &TypeTable::default()));
}

/// A literal of an object type that lacks a typed property is an ordinary literal, in a bundler's
/// tree and in the source as written: never an error or a dropped entry. A typed property declared
/// optional is a hint.
#[test]
fn a_typed_literal_without_its_rules_is_a_hint() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let src = "function f(): { x: f64; y: f64; r?: i32 } { return { x: 1 } as any }
const p: { x: f64; y: f64 } = { y: 2 } as any
const q: any = f()
q.x = '3'
;(p as any).y = '4'
throw [q.x, typeof q.x, p.y, typeof p.y].join(' ');
";
    let (annotated, stripped, types, cm) = object_trees(src);
    let (dis, used) = compile(&stripped, &cm, &types).unwrap_or_else(|e| panic!("{e}"));
    assert!(used.dropped.is_empty(), "{used:?}");
    assert!(!dis.contains("typed {"), "{dis}");
    assert_eq!(run(&stripped, &cm, &types), "3 string 4 string");
    let check = tsundere_compiler::check(&stripped, &cm, &globals(), &types, &HashMap::new(), &Default::default()).errors;
    assert!(check.is_empty(), "{check:#?}");
    let check = tsundere_compiler::check(&annotated, &cm, &globals(), &TypeTable::default(), &HashMap::new(), &Default::default()).errors;
    assert!(check.is_empty(), "{check:#?}");
    let (dis, _) = compile(&annotated, &cm, &TypeTable::default()).unwrap_or_else(|e| panic!("{e}"));
    assert!(!dis.contains("typed {"), "{dis}");
}
