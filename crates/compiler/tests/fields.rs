//! Declared fields (docs/language.md, "Declared fields"; `src/compile/structs`, `decl_field`): a
//! read or a write of a field of any kind off a receiver predicted an instance of its class is
//! `GetFieldD` / `SetFieldD`, in every context and with any receiver expression; the predictions a
//! chain of them takes (a field's hint, an inherited one, an element of a class array, a getter's
//! result, a bundler's table); and what stays the generic instruction (a typed field's write, an
//! object type's property, a class with no hint, a method). The test net checks that what they
//! compute is the read as written; these check that the instructions are where they should be, and
//! that a module with them verifies, runs and round-trips through a bytecode file.

use std::collections::HashMap;
use std::sync::Mutex;

use swc_common::sync::Lrc;
use swc_common::{BytePos, SourceMap};
use swc_ecma_ast::*;
use swc_ecma_visit::{Visit, VisitWith};
use tsundere_compiler::{Hint, Target, TargetKind, TypeTable};

// The compiler interns names in the runtime's process-wide state, which is not thread-safe.
static LOCK: Mutex<()> = Mutex::new(());

fn globals() -> Vec<&'static str> {
    tsundere_builtins::REALM.global_names()
}

/// The disassembly of the function `name` in a disassembly.
fn function<'a>(dis: &'a str, name: &str) -> &'a str {
    dis.split("fn #").find(|f| f.split_whitespace().nth(1) == Some(name)).unwrap_or_else(|| panic!("no function {name} in\n{dis}"))
}

/// The instructions of a function's disassembly that read or write the field `field`, by opcode.
fn ops_of(f: &str, field: &str) -> Vec<String> {
    f.lines().filter(|l| l.trim_end().ends_with(&format!(".{field}"))).filter_map(|l| l.split_whitespace().nth(1).map(String::from)).collect()
}

#[track_caller]
fn expect(f: &str, field: &str, want: &[&str]) {
    assert_eq!(ops_of(f, field), want, "`.{field}` in:\n{f}");
}

/// The module of the TypeScript `src`, verified, and its disassembly.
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

const CLASSES: &str = "
class Vec3 { x: f64 = 0; y: f64 = 0; z: f64 = 0 }
class Body {
  pos: Vec3 = new Vec3()
  name: string = 'b'
  mass: number = 2
  update(dt: number): number { return this.mass * dt }
}
class Ent {
  body: Body = new Body()
  items: Body[] = [new Body()]
  label = 'e'
  get first(): Body { return this.items[0] }
}
class Derived extends Ent { more = 1 }
interface Shape { name: string; pos: Vec3 }
class Plain { a = 1; b = 'x' }
function make(): Ent { return new Ent() }
function take(...xs: unknown[]): number { return xs.length }
";

/// Every context of a read: alone, an argument, a call's receiver, a chain of three, an element of
/// a class array, a getter's result, a call's result, `new`'s, an optional chain, a comparison and
/// generic arithmetic, a template; writes plain, compound, `++`, logical.
#[test]
fn a_declared_field_is_read_and_written_guarded_everywhere() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let src = format!(
        "{CLASSES}
function reads(e: Ent, d: Derived): number {{
  const lone = e.label
  take(e.label, e.body.name)
  const r = e.body.update(2)
  const x = e.body.pos.x + 1
  const m = e.items[0].mass
  const f = e.first.name
  const c = make().label + new Ent().label
  const o = e?.label
  const cmp = e.body.mass < r
  const t = `${{e.body.name}}`
  return take(lone, r, x, m, f, c, o, cmp, t, d.body.name)
}}
function writes(e: Ent): void {{
  e.label = 'w'
  e.label += '!'
  e.body.mass++
  e.body.name ||= 'n'
  e.body.pos = new Vec3()
  e.body.pos.x = 1.5
}}
throw [reads(new Ent(), new Derived()), writes(new Ent())].join(' ')
"
    );
    let (m, dis) = build(&src);
    let reads = function(&dis, "reads");
    expect(reads, "label", &["GetFieldD", "GetFieldD", "GetFieldD", "GetFieldD", "GetFieldD"]);
    expect(reads, "body", &["GetFieldD", "GetFieldD", "GetFieldD", "GetFieldD", "GetFieldD", "GetFieldD"]);
    expect(reads, "pos", &["GetFieldD"]);
    expect(reads, "items", &["GetFieldD"]);
    // A getter is no field (its read as written), its result predicted by its declaration.
    expect(reads, "first", &["GetProp"]);
    expect(reads, "name", &["GetFieldD", "GetFieldD", "GetFieldD", "GetFieldD"]);
    // A method is no field.
    expect(reads, "update", &["GetProp"]);
    let writes = function(&dis, "writes");
    expect(writes, "label", &["SetFieldD", "GetFieldD", "SetFieldD"]);
    expect(writes, "mass", &["GetFieldD", "SetFieldD"]);
    expect(writes, "name", &["GetFieldD", "SetFieldD"]);
    expect(writes, "pos", &["SetFieldD", "GetFieldD"]);
    // A typed field's write of an untyped value converts: the property write as written, which
    // the interpreter caches as `SetPropNum`.
    expect(writes, "x", &["SetProp"]);
    assert_eq!(run(m), "10 ");
}

/// What stays the generic instruction: an object type's property (its literals have their keys in
/// their own orders), a class whose fields declare nothing, `TSUN_GUARDED`'s comparison aside.
#[test]
fn only_a_class_layout_is_declared_fields() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let src = format!(
        "{CLASSES}
function shape(s: Shape): string {{ return s.name + s.pos.x }}
function plain(p: Plain): string {{ return p.a + p.b }}
function any(x: any): string {{ return x.label }}
throw [shape({{ name: 'n', pos: new Vec3() }}), plain(new Plain()), any(new Ent())].join(' ')
"
    );
    let (m, dis) = build(&src);
    expect(function(&dis, "shape"), "name", &["GetProp"]);
    expect(function(&dis, "plain"), "a", &["GetProp"]);
    expect(function(&dis, "any"), "label", &["GetProp"]);
    assert_eq!(run(m), "n0 1x e");
}

/// Where the receiver is no predicted instance at run time, the instruction is the read or the
/// write as written: the same values, the same TypeError.
#[test]
fn a_wrong_receiver_reads_and_writes_as_written() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let src = format!(
        "{CLASSES}
function get(e: Ent): unknown {{ return e.label }}
function set(e: Ent, v: unknown): unknown {{ e.label = v; return e.label }}
const out: unknown[] = [get(new Ent()), get({{ label: 7 }} as any), get(Object.create({{ label: 'proto' }})), get('str' as any)]
const frozen = Object.freeze(new Ent())
for (const x of [new Ent(), {{}}, frozen, 5, null]) {{
  try {{ out.push(set(x as any, 'v')) }} catch (e) {{ out.push((e as Error).message) }}
}}
throw out.join('|')
"
    );
    let (m, dis) = build(&src);
    expect(function(&dis, "get"), "label", &["GetFieldD"]);
    expect(function(&dis, "set"), "label", &["SetFieldD", "GetFieldD"]);
    assert_eq!(
        run(m),
        "e|7|proto||v|v|Cannot assign to read only property 'label' of object '#<Ent>'|Cannot create property 'label' on number '5'|Cannot set properties of null (setting 'label')"
    );
}

/// The module through a bytecode file, written and read back (the reader verifies it): the
/// instructions survive with their names, their caches empty.
#[test]
fn declared_fields_round_trip_through_a_bytecode_file() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let src = format!("{CLASSES}\nfunction f(e: Ent): string {{ e.label = e.body.name; return e.label }}\nthrow f(new Ent())\n");
    let (m, dis) = build(&src);
    let back = {
        let _vm = tsundere_core::Vm::new(&tsundere_builtins::REALM);
        let bytes = tsundere_core::bytecode::write(&m, globals().len(), true).unwrap_or_else(|e| panic!("{e}"));
        tsundere_core::bytecode::read(&bytes, &globals()).unwrap_or_else(|e| panic!("{e}"))
    };
    assert_eq!(tsundere_core::dis::module(&back), dis);
    assert_eq!(run(back), "b");
}

/// Where a tree's members start, for a table: each class by its name, each getter's function by
/// `Class.name`, each read `x.name` by the name.
#[derive(Default)]
struct Places {
    classes: HashMap<String, BytePos>,
    getters: HashMap<String, BytePos>,
    reads: Vec<(String, BytePos)>,
    class: Vec<String>,
}

impl Visit for Places {
    fn visit_class_decl(&mut self, c: &ClassDecl) {
        self.classes.insert(c.ident.sym.to_string(), c.class.span.lo);
        self.class.push(c.ident.sym.to_string());
        c.visit_children_with(self);
        self.class.pop();
    }
    fn visit_class_method(&mut self, m: &ClassMethod) {
        if let (Some(class), PropName::Ident(id), MethodKind::Getter) = (self.class.last(), &m.key, m.kind) {
            self.getters.insert(format!("{class}.{}", id.sym), m.function.span.lo);
        }
        m.visit_children_with(self);
    }
    fn visit_member_expr(&mut self, m: &MemberExpr) {
        if let MemberProp::Ident(id) = &m.prop {
            self.reads.push((id.sym.to_string(), id.span.lo));
        }
        m.visit_children_with(self);
    }
}

/// A bundler's tree has no annotation: its table's field hints predict a chain (a field declared
/// with a class), and a getter it names as a read's target predicts the read's value by the
/// getter's result hint, wherever the receiver is no predicted instance.
#[test]
fn a_bundler_table_predicts_chains_and_getter_results() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let src = "class Pos { constructor() { this.x = 1; this.y = 2 } }
class Body { constructor() { this.pos = new Pos(); this.name = 'b' } }
class Holder { constructor() { this.body = new Body() } get world() { return this.body.pos } }
function f(h) { return h.body.pos.x + h.world.y }
throw String(f(new Holder()))
";
    let cm: Lrc<SourceMap> = Default::default();
    let tree = tsundere_compiler::parse(&cm, src, "/app.js").unwrap_or_else(|e| panic!("{e}"));
    let mut p = Places::default();
    tree.visit_with(&mut p);
    let class = |n: &str| p.classes[n];
    let mut types = TypeTable::default();
    types.field_hints.insert(class("Pos"), vec![("x".into(), Hint::Number), ("y".into(), Hint::Number)]);
    types.field_hints.insert(class("Body"), vec![("pos".into(), Hint::Class(class("Pos"))), ("name".into(), Hint::String)]);
    types.field_hints.insert(class("Holder"), vec![("body".into(), Hint::Class(class("Body")))]);
    let world = p.getters["Holder.world"];
    types.result_hints.insert(world, Hint::Class(class("Pos")));
    for (n, at) in &p.reads {
        if n == "world" {
            types.targets.insert(*at, Target { func: world, kind: TargetKind::Getter });
        }
    }
    // `h` itself: a parameter the table predicts.
    let h = {
        struct Param(Option<BytePos>);
        impl Visit for Param {
            fn visit_fn_decl(&mut self, d: &FnDecl) {
                if d.ident.sym == "f"
                    && let Some(Pat::Ident(id)) = d.function.params.first().map(|p| &p.pat)
                {
                    self.0 = Some(id.id.span.lo);
                }
            }
        }
        let mut v = Param(None);
        tree.visit_with(&mut v);
        v.0.unwrap()
    };
    types.hints.insert(h, Hint::Class(class("Holder")));
    let (module, _) = tsundere_compiler::compile_tree(&tree, &cm, &globals(), &HashMap::new(), &types, &Default::default()).unwrap_or_else(|e| panic!("{e}"));
    let dis = {
        let _vm = tsundere_core::Vm::new(&tsundere_builtins::REALM);
        tsundere_core::verify::verify(&module).unwrap_or_else(|e| panic!("{e}"));
        tsundere_core::dis::module(&module)
    };
    let f = function(&dis, "f");
    // The getter the table names is inlined: its body reads `this.body.pos` guarded too, `this`
    // predicted there as in its method.
    expect(f, "body", &["GetFieldD", "GetFieldD"]);
    expect(f, "pos", &["GetFieldD", "GetFieldD"]);
    // Read in arithmetic, a number's hint: the converting read, which predicts too.
    expect(f, "x", &["GetPropN"]);
    expect(f, "world", &["GetProp"]);
    expect(f, "y", &["GetPropN"]);
    assert_eq!(run(module), "3");
}
