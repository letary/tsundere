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

/// A class a variable names (a bundler writes every class so) is a base class as a declared one is:
/// its fields are its subclasses' too. One whose variable the module assigns says nothing.
#[test]
fn a_class_expression_s_fields_are_inherited() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let src = "
const Ev = class Event { time: f64 = 0; label: string = 'e'; constructor(t: f64) { this.time = t } };
let Ev2 = class extends Ev { wx: f64 = 0.5; sum() { return this.time * this.wx } tag() { return this.label } };
let Other = class { time: f64 = 0 };
let Ev3 = class extends Other { wx: f64 = 0.5; mul() { return this.time * this.wx } };
Other = class { time = '6' } as any;
function inner(Ev: number) { const Ev2 = Ev + 1; return Ev2 }
function hidden(Ev: any) { const K = class extends Ev { wx: f64 = 2; far() { return this.time * this.wx } }; return new K(3).far() }
throw [new Ev2(8).sum(), new Ev2(8).tag(), new Ev3().mul(), inner(1), hidden(class { time = '4' })].join(' ');
";
    let (m, dis) = build(src);
    expect(function(&dis, "sum"), "time", &["GetFieldNF"]);
    expect(function(&dis, "tag"), "label", &["GetFieldD"]);
    expect(function(&dis, "mul"), "time", &["GetProp"]);
    // Another scope's `Ev` hides nothing of the module's, and is none of it where it is extended.
    expect(function(&dis, "far"), "time", &["GetProp"]);
    let out = run(m);
    assert!(out.ends_with("4 e 0 2 8"), "{out}");
}

/// A class named with type arguments is that class, one layout whatever they are (`Ev<Button>` is
/// an `Ev`), and so is a generic alias of it, its own parameters anything. A type parameter is
/// never the module's type of its name (a class's, a method's, a function's, an arrow's, an
/// alias's), and a field declared with one is an ordinary slot.
#[test]
fn type_arguments_do_not_hide_a_class() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let src = "
class T { x: f64 = 1 }
class Ev<T = any, H = any> {
  time: f64 = 0; target!: T; h?: H
  constructor(t: f64) { this.time = t }
  own(p: T): number { return p.x * 2 }
  each<H>(p: H): number { return p.x * 2 }
}
class Ev2D<T = any> extends Ev<T> { wx: f64 = 0.5 }
class Holder { t: T = new T() }
type Alias<T> = Ev<T>;
type Maybe<T> = Ev<T> | null;
type Itself<T> = T;
type Pt<T> = { x: f64; tag: T };
function plain(ev: Ev): f64 { return ev.time * 2 }
function generic(ev: Ev<string, number>): f64 { return ev.time * 2 }
function alias(ev: Alias<string>): f64 { return ev.time * 2 }
function maybe(ev: Maybe<Date>): f64 { return ev!.time * 2 }
function sub(ev: Ev2D<T>): f64 { return ev.time * ev.wx }
function itself(p: Itself<Date>): number { return p.x * 2 }
function param<T>(p: T): number { return p.x * 2 }
const arrow = <T>(p: T): number => p.x * 2;
function target(ev: Ev<T>): number { return ev.target.x * 2 }
function held(h: Holder): number { return h.t.x * 2 }
function pt(p: Pt<string>): f64 { return p.x * 2 }
const t = new T();
const e = new Ev<T>(3);
e.target = t;
throw [plain(e), generic(new Ev(4)), alias(e), maybe(e), sub(new Ev2D<T>(2)), itself(t), param(t), arrow(t), target(e), held(new Holder()), e.own(t), e.each(t), pt({ x: 4, tag: 'p' })].join(' ');
";
    let (m, dis) = build(src);
    for f in ["plain", "generic", "alias", "maybe", "sub"] {
        expect(function(&dis, f), "time", &["GetFieldNF"]);
    }
    expect(function(&dis, "sub"), "wx", &["GetFieldNF"]);
    for f in ["itself", "param", "arrow", "own", "each"] {
        expect(function(&dis, f), "x", &["GetProp"]);
    }
    expect(function(&dis, "target"), "target", &["GetFieldD"]);
    expect(function(&dis, "target"), "x", &["GetProp"]);
    // Where `T` is no parameter it is the class.
    expect(function(&dis, "held"), "x", &["GetFieldNF"]);
    // A generic alias of an object type is that type: its `f64` property is typed.
    expect(function(&dis, "pt"), "x", &["GetFieldNF"]);
    assert_eq!(run(m), "6 8 6 6 1 2 2 2 2 2 2 2 8");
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

/// A field initialised with `undefined` by name is a constant where it is the global's
/// (`fresh::constant`): the class's `new` is `NewStruct`, its constructor `InitFields`, its
/// layout's value undefined. Where a binding of that name is in the class's scope (a parameter,
/// a block's `const`, the class's own name) the class keeps its `new` and its definitions as
/// written. Verified, run and round-tripped through a bytecode file.
#[test]
fn an_undefined_initialiser_is_a_constant_where_it_is_the_global() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let src = "
class G { h: object | undefined = undefined; x: f64 = 0; constructor(x: number) { this.x = x } }
function g(x: number): G { return new G(x) }
function param(undefined: number) { class P { u = undefined; again(): P { return new P() } } return new P().again().u }
function block() { const undefined = 'b'; class B { u = undefined; again(): B { return new B() } } return new B().again().u }
const N = class undefined { u = undefined; again() { return new N() } }
throw [g(1).h, g(2).x, param(3), block(), new N().again().u === N].join(' ')
";
    let (m, dis) = build(src);
    let has = |f: &str, op: &str| function(&dis, f).lines().any(|l| l.split_whitespace().nth(1) == Some(op));
    assert!(has("g", "NewStruct") && has("G", "InitFields"), "{dis}");
    assert!(function(&dis, "G").lines().next().unwrap().contains("layout {h, x: F64} = [undefined, 0.0]"), "{dis}");
    // G's only: none in the shadowed classes' `again`.
    let count = |op: &str| dis.lines().filter(|l| l.split_whitespace().nth(1) == Some(op)).count();
    assert_eq!((count("NewStruct"), count("InitFields")), (1, 1), "{dis}");
    let back = {
        let _vm = tsundere_core::Vm::new(&tsundere_builtins::REALM);
        let bytes = tsundere_core::bytecode::write(&m, globals().len(), true).unwrap_or_else(|e| panic!("{e}"));
        tsundere_core::bytecode::read(&bytes, &globals()).unwrap_or_else(|e| panic!("{e}"))
    };
    assert_eq!(tsundere_core::dis::module(&back), dis);
    assert_eq!(run(back), " 2 3 b true");
}

/// A field initialised with a string literal (`fresh::Direct::strings`): its layout's value is a
/// placeholder, undefined; each `NewStruct` of the class loads the string into a register of its
/// own after the call's arguments (one for each field, the same text twice too) and names it as
/// that field's argument, unless the constructor's path stores a parameter there; the class's
/// constructor has no `InitFields`. A string on a number field, a template literal: the `new` as
/// written. Verified, run and round-tripped through a bytecode file.
#[test]
fn a_string_initialiser_is_an_argument_of_new_struct() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let src = "
class S { a = 's'; x: f64 = 0; b = 's'; n = null; u = undefined; k = 2; constructor(x: number) { this.x = x } }
function s(x: number): S { return new S(x) }
class O { t = 'o'; constructor(t: string) { this.t = t } }
function o(t: string): O { return new O(t) }
class Z { t = 'z' }
function z(): Z { return new Z() }
class F { x: f64 = 'f' as any }
function f(): F { return new F() }
class T { t = `t` }
function t(): T { return new T() }
const v = s(4)
throw [v.a, v.x, v.b, v.n, v.u, v.k, Object.keys(v).join(), o('p').t, z().t, f().x, t().t].join(' ')
";
    let (m, dis) = build(src);
    let ops = |f: &str| function(&dis, f).lines().filter_map(|l| l.split_whitespace().nth(1).map(String::from)).collect::<Vec<_>>();
    let has = |f: &str, op: &str| ops(f).iter().any(|o| o == op);
    // S: the two strings in two registers after the one argument, fields 0 and 2.
    let site = function(&dis, "s").lines().find(|l| l.contains("NewStruct")).unwrap_or_else(|| panic!("{dis}"));
    assert!(site.contains(" x3 ") && site.contains("args 0x201"), "{site}");
    assert_eq!(function(&dis, "s").matches("LoadK").count(), 2, "{dis}");
    assert!(function(&dis, "S").lines().next().unwrap().contains("= [undefined, 0.0, undefined, null, undefined, 2]"), "{dis}");
    assert!(!has("S", "InitFields"), "{dis}");
    // O: the constructor stores its parameter into the string field: no string loaded.
    assert!(has("o", "NewStruct") && !has("o", "LoadK"), "{dis}");
    assert!(has("z", "NewStruct") && has("z", "LoadK"), "{dis}");
    assert!(!has("f", "NewStruct") && !has("t", "NewStruct"), "{dis}");
    let back = {
        let _vm = tsundere_core::Vm::new(&tsundere_builtins::REALM);
        let bytes = tsundere_core::bytecode::write(&m, globals().len(), true).unwrap_or_else(|e| panic!("{e}"));
        tsundere_core::bytecode::read(&bytes, &globals()).unwrap_or_else(|e| panic!("{e}"))
    };
    assert_eq!(tsundere_core::dis::module(&back), dis);
    // (A number field converts what it is given: docs/language.md, "Typed fields".)
    assert_eq!(run(back), "s 4 s   2 a,x,b,n,u,k p z NaN t");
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

/// The instructions of a function's disassembly that read or write the field `field`, a guard's
/// with its miss too, by opcode.
fn all_ops_of(f: &str, field: &str) -> Vec<String> {
    let name = format!(".{field}");
    f.lines().filter(|l| l.split_whitespace().any(|w| w == name)).filter_map(|l| l.split_whitespace().nth(1).map(String::from)).collect()
}

/// The object literals a function makes, by whether each is in a typed layout (`typed {...}`).
fn literals(f: &str) -> Vec<bool> {
    f.lines().filter(|l| l.split_whitespace().nth(1) == Some("NewObj")).map(|l| l.contains(" typed {")).collect()
}

/// An array of an object type with typed properties (an interface's, an alias's: `Finger[]`)
/// predicts its elements as a class array does: `a[i].x`, `const p = a[i]`, `a[i].x op= e` and a
/// nested array's element are typed reads and writes; a plain store stays the write as written, as
/// a class's. An array literal of a place declared so makes its object literals in the type's
/// layout (a binding's, a result's, a field's, a literal's property's), not one with a spread; so
/// do `a.push({ ... })` and `a[i] = { ... }`. What they compute is the untyped program's.
#[test]
fn an_array_of_an_object_type_predicts_its_elements() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let src = "
interface Finger { id: i32; x: f64; y: f64 }
type Pt = { x: f64; y: f64 }
interface Shape { name: string; pts: Pt[] }
class Hand { pts: Pt[] = [{ x: 1, y: 2 }] }
const fs: Finger[] = [{ id: 1, x: 2, y: 3 }, { id: 2, x: 5, y: 7 }]
fs.push({ id: 3, x: 1, y: 1 })
function read(a: Finger[], i: i32): f64 { return a[i].x - a[i].y }
function bind(a: Pt[], i: i32): f64 { const p = a[i]; return p.x * p.y }
function store(a: Finger[], i: i32, v: f64): void { a[i].x = v; a[i].y += v; a[i].id = a[i].id + 1 }
function nested(s: Shape, i: i32): f64 { return s.pts[i].x + s.pts[i].y }
function made(k: f64): Pt[] { return [{ x: k, y: 0 }, { x: 0, y: k }] }
function spread(k: f64): Pt[] { return [...made(k), { x: k, y: k }] }
function plain(a: { x: number; y: number }[], i: i32): number { const p = a[i]; return p.x - p.y }
const shape: Shape = { name: 's', pts: [{ x: 4, y: 5 }] }
store(fs, 0, 0.5)
const out: unknown[] = [read(fs, 0), read(fs, 2), bind(made(3), 0), bind(new Hand().pts, 0), nested(shape, 0), fs[0].id, spread(2).length]
try { read(fs, 9) } catch (e) { out.push((e as Error).constructor.name) }
fs[1] = { x: 1, y: 2, id: 0, z: 1 } as any
out.push(read(fs, 1), plain([{ x: 3, y: 1 }], 0))
throw out.join(' ')
";
    let (m, dis) = build(src);
    let read = function(&dis, "read");
    // An element's field in one instruction (`GetElemFN`, tests/elem_fields.rs).
    assert_eq!(all_ops_of(read, "x"), ["GetElemFN"], "{read}");
    assert_eq!(all_ops_of(read, "y"), ["GetElemFN"], "{read}");
    assert!(read.contains("SubF"), "{read}");
    let bind = function(&dis, "bind");
    expect(bind, "x", &["GetFieldNF"]);
    let store = function(&dis, "store");
    expect(store, "x", &["SetProp"]);
    assert_eq!(all_ops_of(store, "y"), ["GetFieldF", "SetFieldF", "GetProp", "SetProp"], "{store}");
    assert_eq!(all_ops_of(store, "id"), ["GetFieldW", "SetFieldW", "GetProp", "SetProp"], "{store}");
    assert_eq!(all_ops_of(function(&dis, "nested"), "x"), ["GetElemFN"], "{dis}");
    // A `number` property stays a hint: a converting read, no layout.
    expect(function(&dis, "plain"), "x", &["GetPropN"]);
    // The array literal's two, the pushed one, the shape's (no typed property: neither it nor its
    // array's element), the element assigned (`fs[1] = { ... }`), `plain`'s argument.
    assert_eq!(literals(function(&dis, "<main>")), [true, true, true, false, false, true, false]);
    assert_eq!(literals(function(&dis, "made")), [true, true]);
    assert_eq!(literals(function(&dis, "spread")), [false]);
    assert_eq!(literals(function(&dis, "Hand")), [true]);
    assert_eq!(run(m), "-3 0 0 2 9 2 3 TypeError -1 2");
}

/// A call of a pure `Math` function of the realm in a region (`p.x op= ...`): `MathNF`, whose miss
/// restarts the region as written; `Math.random` (no kernel, and not pure) keeps the region out.
#[test]
fn a_math_call_is_an_operation_of_a_region() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let src = "
class Totals { spread: f64 = 0; n: i32 = 0 }
function add(t: Totals, dx: f64, dy: f64): void { t.spread += Math.sqrt(dx * dx + dy * dy) * 0.001 }
function set(t: Totals, x: f64): void { t.spread = Math.max(x, t.spread) * 2 }
function rnd(t: Totals): void { t.spread += Math.random() * 0 }
const t = new Totals()
add(t, 3, 4)
set(t, 1)
rnd(t)
throw String(t.spread)
";
    let (m, dis) = build(src);
    let add = function(&dis, "add");
    assert_eq!(all_ops_of(add, "spread"), ["GetFieldF", "SetFieldF", "GetProp", "SetProp"], "{add}");
    assert!(add.contains("MathNF") && add.contains("MulKF") && add.contains("AddF"), "{add}");
    let set = function(&dis, "set");
    assert_eq!(all_ops_of(set, "spread"), ["GetFieldF", "SetFieldF", "GetFieldD", "SetProp"], "{set}");
    assert!(set.contains("MathNF"), "{set}");
    assert!(!function(&dis, "rnd").contains("MathNF"), "{}", function(&dis, "rnd"));
    assert_eq!(run(m), "2");
}
