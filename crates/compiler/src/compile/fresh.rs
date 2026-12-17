//! Arrays made dense where they are made (docs/language.md, "How typed code is compiled"): an
//! array literal passed to a function or a constructor that is known at the call and stores the
//! parameter into a place declared `f64[]` / `i32[]` before anything else names it is made dense
//! right after the literal (`ToDense`), so the `ToDense` of that place finds it of its kind and
//! costs nothing, and compiled code makes such a literal dense at once (its values compiled numbers:
//! `codegen::dense_literal`, `dense_template`).
//!
//! - **The callee** is a module-level function (a declaration, or a `const` / `let` initialised
//!   with an arrow or a function expression) or a class that extends nothing (a declaration, or a
//!   `const` / `let` of a class expression), called by its name where no local of that name is
//!   between, and the module never assigns that name (`infer::module_writes`): the function the
//!   call runs is the one read here. A call before the binding's declaration has run reads it in its
//!   dead zone and raises before any argument is made. Inside a class, the class expression's own
//!   name (a constant bound to the class itself: `let y = class Mat4 { ... }` calls `new Mat4(...)`
//!   in its methods) is that class, at any depth (`DenseCallees::classes`).
//! - **The flow**: on the path the call's constant arguments choose through the callee's tests of
//!   its parameters (`if (own)`, `if (!own)`), the first statement that names the parameter is its
//!   store into a dense place: in a constructor `this.f = p`, `f` a hinted class's field declared
//!   `f64[]` / `i32[]`; in any of them `new C(..., p, ...)` /
//!   `g(..., p, ...)` (returned, or a statement of its own, or an arrow's body), a callee of the
//!   same kind whose parameter at that place is such a flow given that call's own constant
//!   arguments, `p` named by no other argument. The SDK's `new Mat4([...16], true)`, which the
//!   bundler writes for `fromArray([...16])`, is the first form; `fromArray` itself the second.
//! - **Why it is the same program**: the store makes the array dense in place (`ToDense`), and
//!   making the literal dense at its creation instead changes nothing a program can see: nothing
//!   between the two can reach the literal (it is in a register of the caller, then the callee's
//!   parameter, which no statement before the store names; a function that names `arguments` or
//!   `eval` has no such parameter), and the conversion runs no code. So any literal qualifies (a
//!   value that is no number, a hole, convert the same either way). On a path that does not reach
//!   the store (a test the constant arguments do not decide, a statement that names the parameter
//!   first), nothing is made dense.
//! - **What is not done**: a parameter declared `f64[]` / `i32[]` alone (a prediction, not a dense
//!   place: the caller's array stays the caller's, "Dense stores"); a call through a value, a method
//!   (`a.mul(b)`), a callee the module assigns: the callee is unknown at the call, and no rule
//!   without a guard is sound there (a dense array is strict: an ordinary `number[]` made dense
//!   would throw where JS makes a hole). A `slice()` or `new Array(n)` passed: not provably fresh
//!   (`slice` may be any method), and the place's own `ToDense` converts it in place as before.
//!
//! The same walk gives `new` of a class without its call (`NewStruct`, `calls::new_struct` in the
//! VM): a class compiled with its layout whose instances get nothing but the fields its layout
//! lists, each initialiser a constant (`Direct`: no parent, no private member, no field under a
//! computed name), whose constructor's path, chosen by the call's constant arguments through its
//! tests of its parameters' truthiness, does nothing but store parameters into fields (`this.f =
//! p`, in statements, blocks and comma expressions) up to its end or a `return;` (`StorePath`). At
//! such a `new` of a class known at the call (as above), every argument still made, the instance
//! is made with each field given its argument, its other fields their initialisers' constants
//! (`Proto::layout_values`; a string literal, no constant there, loaded into the window after the
//! arguments and given as one more: `Direct::strings`): `NewStruct` names the constructor's function and which argument each
//! field takes (by the layout's place of the field), and misses (to the `new` as written, placed
//! after the statement as a converting read's stub is) when the callee is no closure of that
//! function, a number field's argument is no number or the instance's shape is not the layout of
//! exactly its own fields (a name its layout leaves out for a property up the prototype chain: a
//! setter there, which the constructor's assignment calls; the constructor's cache,
//! `Proto::inst_whole`). Why it is the same program: the constructor would run nothing but those
//! stores (a number given to a number field stored as its kind, a reference as it is, an array
//! given to an `f64[]` / `i32[]` field made dense first, as its store makes it) after its
//! initialisers (each a constant or a string into its own slot, which a definition there
//! writes; a string's count the slot's, moved out of its register), and an
//! instance no code saw yet cannot tell when it was made. A hoisted function compiled before the
//! class names its constructor once it is compiled (`fix_new_structs`).

use std::collections::HashMap;

use swc_common::BytePos;
use swc_ecma_ast::*;
use swc_ecma_visit::{Visit, VisitWith};

use tsundere_core::Value;
use tsundere_core::opcode::{Op, enc_abc};

use super::convert::Stub;
use super::expr::unparen;
use super::scope::{Binding, Kind};
use super::structs::Structs;
use super::typed::Ty;
use super::{Compiler, Patch, R};

/// A parameter of a module-level function or constructor that an array literal passed to it is
/// made dense for (see the module comment).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct DenseParam {
    pub(super) index: usize,
    pub(super) kind: Ty,
    /// The truthiness each of these arguments (by index; a missing one is undefined) must have at
    /// the call: the callee's path to its store.
    pub(super) conds: Vec<(usize, bool)>,
}

/// The module's functions and classes whose parameters take arrays made dense: by name, functions
/// (`calls`) and classes (`news`); and every class whose constructor's do, by where its node
/// starts (`classes`: what a class expression's own name, bound inside it, calls). And for
/// `NewStruct`: the module's classes by name (`class_at`, under the same rules as `news`), each
/// class whose instances get nothing but its layout's fields with constant initialisers
/// (`direct`, by where its node starts), and the paths of such a class's constructor that only
/// store its parameters (`stores`, by the same).
#[derive(Default)]
pub(super) struct DenseCallees {
    pub(super) calls: HashMap<String, Vec<DenseParam>>,
    pub(super) news: HashMap<String, Vec<DenseParam>>,
    pub(super) classes: HashMap<BytePos, Vec<DenseParam>>,
    pub(super) class_at: HashMap<String, BytePos>,
    pub(super) stores: HashMap<BytePos, Vec<StorePath>>,
    pub(super) direct: HashMap<BytePos, Direct>,
}

/// A class whose `new` may be made without its call (`NewStruct`; see the module
/// comment): one that extends nothing, compiled with its layout (`Proto::layout_fields`: a
/// TypeScript source's, a bundler's tree's), whose instances get nothing at their `new` but the
/// fields its layout lists (`class::layout_names`: no field under a computed name, no private
/// member, no `accessor`), each initialiser a constant of no heap value (`constant`) or, on a
/// field of no number kind, a string literal (`strings`). Its layout's names in order with their
/// kinds (`Structs::field_kinds`: `F64` / `I32` a typed field's, `Dyn` any other), and the value
/// each holds once the initialisers ran, undefined for a string's (`Proto::layout_values`, which
/// `class.rs` gives the constructor's proto).
pub(super) struct Direct {
    pub(super) fields: Vec<(String, Option<Ty>)>,
    pub(super) values: Vec<Value>,
    /// The fields whose initialiser is a string literal, by their place, with the literal. Their
    /// `values` hold undefined, a placeholder: a layout value is no heap value (nothing counts
    /// it, and a bytecode file writes numbers and primitives there). So each `NewStruct` of the
    /// class gives such a field an argument (the string loaded into the window after the call's
    /// own, `new_struct`, unless the constructor's path stores a parameter there), and its
    /// constructor has no `InitFields` (which would write the placeholder): it defines its fields
    /// as written.
    pub(super) strings: Vec<(usize, Str)>,
    /// An initialiser is `undefined` by name: the global's value only where no binding of that
    /// name is in the class's scope, which this walk does not see; the class's compile decides
    /// (`class.rs`, as `Compiler::const_prim` does), and the class is no `Direct` where one is.
    pub(super) names_undefined: bool,
}

/// The value of a field's initialiser that is a constant of no heap value, as the field holds it
/// once defined: a number literal (signed or in parentheses: `const_num`) as the compiler makes
/// it (`Value::literal`: -0 a double), `true`, `false`, `null`, `void` of a literal, `undefined`
/// by name (`Direct::names_undefined`: the global's, which the class's compile checks); for a
/// field of kind `F64` / `I32`, only a number, converted as `DefField` converts it (`+x`, `x | 0`).
fn constant(e: &Expr, kind: Ty) -> Option<Value> {
    if let Some(n) = super::expr::const_num(e) {
        return Some(match kind {
            Ty::F64 => Value::number(n),
            Ty::I32 => Value::int(tsundere_core::number::to_int32(n)),
            Ty::Dyn => Value::literal(n),
        });
    }
    if kind != Ty::Dyn {
        return None;
    }
    match unparen(e) {
        Expr::Lit(Lit::Bool(b)) => Some(if b.value { Value::TRUE } else { Value::FALSE }),
        Expr::Lit(Lit::Null(_)) => Some(Value::NULL),
        Expr::Unary(u) if u.op == UnaryOp::Void && matches!(unparen(&u.arg), Expr::Lit(Lit::Num(_) | Lit::Bool(_) | Lit::Null(_))) => Some(Value::UNDEFINED),
        Expr::Ident(id) if id.sym == "undefined" => Some(Value::UNDEFINED),
        _ => None,
    }
}

/// The class `c` as an ordinary class whose `new` may be made without its call (`Direct`), when it
/// is one: `s` knows its typed fields.
fn direct_class(c: &Class, s: &Structs) -> Option<Direct> {
    if c.super_class.is_some() {
        return None;
    }
    let (names, whole) = super::class::layout_names(c);
    if !whole || names.is_empty() || names.len() > tsundere_core::func::MAX_LAYOUT_FIELDS {
        return None;
    }
    let kinds = s.field_kinds.get(&c.span.lo);
    let kind = |n: &str| kinds.and_then(|k| k.iter().find(|(m, _)| m == n)).map_or(Ty::Dyn, |(_, t)| *t);
    let mut values: Vec<Value> = vec![Value::UNDEFINED; names.len()];
    let mut names_undefined = false;
    let mut strings: Vec<(usize, Str)> = Vec::new();
    for m in &c.body {
        match m {
            ClassMember::ClassProp(p) if p.is_static || p.declare || p.is_abstract => {}
            ClassMember::ClassProp(p) => {
                // Each field under a name the layout lists (`__proto__` is none), defined in order:
                // a name given twice holds the later initialiser's value.
                let name = match &p.key {
                    PropName::Ident(i) => i.sym.to_string(),
                    PropName::Str(s) => s.value.as_str()?.to_string(),
                    _ => return None,
                };
                let j = names.iter().position(|n| *n == name)?;
                strings.retain(|(k, _)| *k != j);
                values[j] = match &p.value {
                    // A string on a field of no number kind (a placeholder: `Direct::strings`).
                    Some(e) if kind(&name) == Ty::Dyn && matches!(unparen(e), Expr::Lit(Lit::Str(_))) => {
                        let Expr::Lit(Lit::Str(lit)) = unparen(e) else { unreachable!() };
                        strings.push((j, lit.clone()));
                        Value::UNDEFINED
                    }
                    Some(e) => {
                        names_undefined |= matches!(unparen(e), Expr::Ident(id) if id.sym == "undefined");
                        constant(e, kind(&name))?
                    }
                    None if kind(&name) == Ty::Dyn => Value::UNDEFINED,
                    None => return None,
                };
            }
            ClassMember::PrivateProp(p) if !p.is_static => return None,
            ClassMember::PrivateMethod(p) if !p.is_static => return None,
            ClassMember::AutoAccessor(_) => return None,
            _ => {}
        }
    }
    Some(Direct { fields: names.iter().map(|n| (n.clone(), Some(kind(n)))).collect(), values, names_undefined, strings })
}

/// A `NewStruct` the compiler makes (`new_struct_site`): the class, each field's argument (four
/// bits a field), the dense word (two bits a field), and the string literals loaded after the
/// call's arguments, in order: the arguments `n`, `n + 1`, ... of the `NewStruct`, which the map
/// gives their fields (`Direct::strings`).
pub(super) struct StructSite {
    class: BytePos,
    map: u64,
    bits: u32,
    strings: Vec<Str>,
}

/// The registers a function may have (`Compiler::alloc`'s bound).
const MAX_REGS: usize = 250;

/// A path through a class's constructor, from its entry to its end, on which it does nothing but
/// store its parameters into its fields (`NewStruct`, `calls::new_struct` in the VM):
/// the truthiness of the parameters its tests take on the way, and the stores, each a field (its
/// slot) and the parameter it takes.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct StorePath {
    pub(super) conds: Vec<(usize, bool)>,
    pub(super) stores: Vec<(usize, usize)>,
}

/// The stores of `e`, a statement's expression, when it is nothing else: `this.f = p` of a field and
/// a parameter, or a sequence of them.
fn field_stores(e: &Expr, params: &[Option<String>], fields: &[String], out: &mut Vec<(usize, usize)>) -> bool {
    match unparen(e) {
        Expr::Seq(s) => s.exprs.iter().all(|x| field_stores(x, params, fields, out)),
        Expr::Assign(a) if a.op == AssignOp::Assign => {
            let AssignTarget::Simple(SimpleAssignTarget::Member(m)) = &a.left else { return false };
            let (Expr::This(_), MemberProp::Ident(f)) = (unparen(&m.obj), &m.prop) else { return false };
            let Expr::Ident(p) = unparen(&a.right) else { return false };
            let (Some(field), Some(param)) = (fields.iter().position(|n| f.sym == *n), params.iter().position(|q| q.as_deref() == Some(p.sym.as_str())))
            else {
                return false;
            };
            out.push((field, param));
            true
        }
        _ => false,
    }
}

/// The store paths (`StorePath`) of the statements `stmts`, then the lists `k` after them (the rest
/// of the blocks they are in), from the path `cur` so far, into `out`. A path that meets anything but
/// a store, a test of a parameter's truthiness (`if`), a block, an empty statement and `return;` is
/// dropped; so is one that stores a field or a parameter twice, or meets a test it decided the
/// other way already. `budget` bounds the walk (each statement visited costs one).
fn store_paths(stmts: &[Stmt], k: &[&[Stmt]], params: &[Option<String>], fields: &[String], cur: StorePath, out: &mut Vec<StorePath>, budget: &mut usize) {
    if *budget == 0 {
        return;
    }
    *budget -= 1;
    let Some((s, tail)) = stmts.split_first() else {
        match k.split_first() {
            Some((next, rest)) => store_paths(next, rest, params, fields, cur, out, budget),
            None => out.push(cur),
        }
        return;
    };
    let mut after: Vec<&[Stmt]> = Vec::with_capacity(k.len() + 1);
    after.push(tail);
    after.extend_from_slice(k);
    match s {
        Stmt::Return(r) if r.arg.is_none() => out.push(cur),
        Stmt::Empty(_) => store_paths(tail, k, params, fields, cur, out, budget),
        Stmt::Block(b) => store_paths(&b.stmts, &after, params, fields, cur, out, budget),
        Stmt::Expr(e) => {
            let mut stores = Vec::new();
            if !field_stores(&e.expr, params, fields, &mut stores) {
                return;
            }
            let mut cur = cur;
            for (f, p) in stores {
                if cur.stores.iter().any(|(g, q)| *g == f || *q == p) {
                    return;
                }
                cur.stores.push((f, p));
            }
            store_paths(tail, k, params, fields, cur, out, budget);
        }
        Stmt::If(i) => {
            let Some((j, t)) = param_test(&i.test, params) else { return };
            for (truth, branch) in [(t, Some(&*i.cons)), (!t, i.alt.as_deref())] {
                if cur.conds.iter().any(|(q, u)| *q == j && *u != truth) {
                    continue;
                }
                let mut c = cur.clone();
                if !c.conds.contains(&(j, truth)) {
                    c.conds.push((j, truth));
                }
                match branch {
                    Some(b) => store_paths(block(b), &after, params, fields, c, out, budget),
                    None => store_paths(tail, k, params, fields, c, out, budget),
                }
            }
        }
        _ => {}
    }
}

/// The store paths of the constructor of the class `c` (`fields`: its layout's fields, whose
/// initialisers are constants, `direct_class`): none when the class extends one, defines anything
/// for its instances besides its fields (a private member), or its constructor takes anything but
/// plain parameters or names `arguments` or `eval`. A class without a constructor has the one path
/// that stores nothing.
///
/// A constructor's typed parameter is a gate at its entry (`objects::gated`), which `NewStruct`
/// does not run, so a path is kept only where the gates change nothing: each typed parameter is
/// stored into a number field (whose argument `NewStruct` requires to be a number, and `+x` of a
/// number is itself), an `i32` one into an `i32` field (which stores `x | 0` as its gate would)
/// and tested by no `if` (`x | 0` can change its truthiness).
fn class_store_paths(c: &Class, fields: &[(String, Option<Ty>)], param_ty: ParamTy) -> Vec<StorePath> {
    if c.super_class.is_some() {
        return Vec::new();
    }
    // (Its initialisers are constants: `direct_class`.)
    let instance_init = c.body.iter().any(|m| match m {
        ClassMember::PrivateProp(p) => !p.is_static,
        ClassMember::PrivateMethod(p) => !p.is_static,
        ClassMember::AutoAccessor(_) => true,
        _ => false,
    });
    if instance_init {
        return Vec::new();
    }
    let ctor = c.body.iter().find_map(|m| match m {
        ClassMember::Constructor(k) if k.body.is_some() => Some(k),
        _ => None,
    });
    let Some(ctor) = ctor else {
        return vec![StorePath { conds: Vec::new(), stores: Vec::new() }];
    };
    let mut params = Vec::new();
    let mut typed = Vec::new();
    for p in &ctor.params {
        match p {
            ParamOrTsParamProp::Param(Param { pat: Pat::Ident(id), .. }) => {
                params.push(Some(id.id.sym.to_string()));
                typed.push(param_ty(id));
            }
            _ => return Vec::new(),
        }
    }
    let body = ctor.body.as_ref().unwrap();
    if mentions(&body.stmts, "\0") {
        return Vec::new();
    }
    let names: Vec<String> = fields.iter().map(|(n, _)| n.clone()).collect();
    let mut out = Vec::new();
    let mut budget = 256;
    store_paths(&body.stmts, &[], &params, &names, StorePath { conds: Vec::new(), stores: Vec::new() }, &mut out, &mut budget);
    if budget == 0 {
        return Vec::new();
    }
    // The gates (see above).
    out.retain(|path| {
        typed.iter().enumerate().filter(|(_, t)| **t != Ty::Dyn).all(|(p, t)| {
            let field = path.stores.iter().find(|(_, q)| *q == p).map(|(f, _)| fields[*f].1);
            match (t, field) {
                (Ty::F64, Some(Some(Ty::F64 | Ty::I32))) => true,
                (Ty::I32, Some(Some(Ty::I32))) => path.conds.iter().all(|(q, _)| *q != p),
                _ => false,
            }
        })
    });
    out
}

/// The declared type of a parameter (its annotation, or the bundler's table): what `dense_callees`
/// needs of a constructor's typed parameters, which are gates.
pub(super) type ParamTy<'a> = &'a dyn Fn(&BindingIdent) -> Ty;

/// Whether `node` names `name`, `arguments` or `eval` (any identifier of those, at any depth).
fn mentions<N: VisitWith<Mentions>>(node: &N, name: &str) -> bool {
    let mut m = Mentions { name: name.to_string(), found: false };
    node.visit_with(&mut m);
    m.found
}

struct Mentions {
    name: String,
    found: bool,
}

impl Visit for Mentions {
    fn visit_ident(&mut self, id: &Ident) {
        if id.sym == *self.name || id.sym == "arguments" || id.sym == "eval" {
            self.found = true;
        }
    }
}

/// Whether `node` declares `name` anywhere (a variable, a parameter, a function, a class): a callee
/// named there may not be the module's.
fn declares<N: VisitWith<Declares>>(node: &N, name: &str) -> bool {
    let mut d = Declares { name: name.to_string(), found: false };
    node.visit_with(&mut d);
    d.found
}

struct Declares {
    name: String,
    found: bool,
}

impl Visit for Declares {
    fn visit_binding_ident(&mut self, b: &BindingIdent) {
        self.found |= b.id.sym == *self.name;
    }
    fn visit_fn_decl(&mut self, f: &FnDecl) {
        self.found |= f.ident.sym == *self.name;
        f.visit_children_with(self);
    }
    fn visit_class_decl(&mut self, c: &ClassDecl) {
        self.found |= c.ident.sym == *self.name;
        c.visit_children_with(self);
    }
    fn visit_fn_expr(&mut self, f: &FnExpr) {
        self.found |= f.ident.as_ref().is_some_and(|i| i.sym == *self.name);
        f.visit_children_with(self);
    }
    fn visit_class_expr(&mut self, c: &ClassExpr) {
        self.found |= c.ident.as_ref().is_some_and(|i| i.sym == *self.name);
        c.visit_children_with(self);
    }
}

/// The truthiness of a literal argument (`true`, `!0`, `1`, `""`, `null`, `void 0`), as
/// `Compiler::const_truthy` has it for the forms that need no scope; `undefined` by name is left
/// out (a local may have that name).
fn literal_truthy(e: &Expr) -> Option<bool> {
    match unparen(e) {
        Expr::Lit(Lit::Bool(b)) => Some(b.value),
        Expr::Lit(Lit::Num(n)) => Some(n.value != 0.0 && !n.value.is_nan()),
        Expr::Lit(Lit::Str(s)) => Some(s.value.to_ill_formed_utf16().next().is_some()),
        Expr::Lit(Lit::Null(_)) => Some(false),
        Expr::Unary(u) if u.op == UnaryOp::Bang => literal_truthy(&u.arg).map(|t| !t),
        Expr::Unary(u) if u.op == UnaryOp::Void => literal_truthy(&u.arg).map(|_| false),
        _ => None,
    }
}

/// A test of a parameter's truthiness: `p`, `!p`, `!!p`: its index and the truthiness the test
/// holds for.
fn param_test(e: &Expr, params: &[Option<String>]) -> Option<(usize, bool)> {
    match unparen(e) {
        Expr::Ident(id) => params.iter().position(|p| p.as_deref() == Some(id.sym.as_str())).map(|j| (j, true)),
        Expr::Unary(u) if u.op == UnaryOp::Bang => param_test(&u.arg, params).map(|(j, t)| (j, !t)),
        _ => None,
    }
}

/// What a function stores its parameter into: its own dense fields (a constructor's), and the
/// callees already known (`DenseCallees`) its body may pass the parameter to.
struct Places<'a> {
    fields: &'a [(String, Ty)],
    known: &'a DenseCallees,
    /// The names the function itself declares (a callee of that name is not the module's).
    shadowed: &'a dyn Fn(&str) -> bool,
}

impl Places<'_> {
    /// `e` stores the parameter `name` into a dense place at once: its kind.
    fn store(&self, e: &Expr, name: &str) -> Option<Ty> {
        let is_param = |x: &Expr| matches!(unparen(x), Expr::Ident(id) if id.sym == name);
        match unparen(e) {
            Expr::Assign(a) if a.op == AssignOp::Assign && is_param(&a.right) => {
                let AssignTarget::Simple(SimpleAssignTarget::Member(m)) = &a.left else { return None };
                let (Expr::This(_), MemberProp::Ident(f)) = (unparen(&m.obj), &m.prop) else { return None };
                self.fields.iter().find(|(n, _)| f.sym == *n).map(|(_, k)| *k)
            }
            Expr::New(n) => self.pass(&n.callee, n.args.as_deref().unwrap_or(&[]), name, true),
            Expr::Call(c) => match &c.callee {
                Callee::Expr(f) => self.pass(f, &c.args, name, false),
                _ => None,
            },
            _ => None,
        }
    }

    /// `callee(args)` passes the parameter `name` as an argument that a known callee stores (see the
    /// module comment): its kind.
    fn pass(&self, callee: &Expr, args: &[ExprOrSpread], name: &str, new: bool) -> Option<Ty> {
        let Expr::Ident(f) = unparen(callee) else { return None };
        if (self.shadowed)(f.sym.as_str()) || args.iter().any(|a| a.spread.is_some()) {
            return None;
        }
        let map = if new { &self.known.news } else { &self.known.calls };
        let params = map.get(f.sym.as_str())?;
        let at = args.iter().position(|a| matches!(unparen(&a.expr), Expr::Ident(id) if id.sym == name))?;
        if args.iter().enumerate().any(|(j, a)| j != at && mentions(&*a.expr, name)) {
            return None;
        }
        let truthy = |j: usize| match args.get(j) {
            Some(a) => literal_truthy(&a.expr),
            None => Some(false),
        };
        params.iter().find(|p| p.index == at && p.conds.iter().all(|(j, t)| truthy(*j) == Some(*t))).map(|p| p.kind)
    }
}

/// What a walk from a function's entry met of the parameter.
enum Met {
    /// The store, of this kind (the tests on the way in the conditions).
    Stored(Ty),
    /// Nothing that names it: the path goes on past these statements, or ends.
    Nothing,
    /// A use of it that is not the store.
    Used,
}

/// The statements of `s` as a block.
fn block(s: &Stmt) -> &[Stmt] {
    match s {
        Stmt::Block(b) => &b.stmts,
        other => core::slice::from_ref(other),
    }
}

/// Walks `stmts` from their start for the first statement that names the parameter `name` (see the
/// module comment): `conds` gathers the tests of other parameters on the path that reaches it.
fn first_use(stmts: &[Stmt], name: &str, params: &[Option<String>], places: &Places, conds: &mut Vec<(usize, bool)>) -> Met {
    for s in stmts {
        let stored = match s {
            Stmt::Expr(e) => places.store(&e.expr, name),
            Stmt::Return(ReturnStmt { arg: Some(e), .. }) => places.store(e, name),
            _ => None,
        };
        if let Some(k) = stored {
            return Met::Stored(k);
        }
        match s {
            Stmt::If(i) if !mentions(&*i.test, name) && param_test(&i.test, params).is_some() => {
                let (j, t) = param_test(&i.test, params).unwrap();
                let at = conds.len();
                conds.push((j, t));
                let cons = first_use(block(&i.cons), name, params, places, conds);
                if let Met::Stored(k) = cons {
                    return Met::Stored(k);
                }
                conds.truncate(at);
                conds.push((j, !t));
                let alt = match &i.alt {
                    Some(a) => first_use(block(a), name, params, places, conds),
                    None => Met::Nothing,
                };
                if let Met::Stored(k) = alt {
                    return Met::Stored(k);
                }
                conds.truncate(at);
                // The path goes on past the `if` through a branch that does not name it.
                match (cons, alt) {
                    (Met::Nothing, Met::Nothing) => {}
                    (Met::Used, Met::Nothing) => conds.push((j, !t)),
                    (Met::Nothing, Met::Used) => conds.push((j, t)),
                    _ => return Met::Used,
                }
            }
            s if mentions(s, name) => return Met::Used,
            // A statement that does not name it: whatever it does, it cannot reach the array.
            _ => {}
        }
    }
    Met::Nothing
}

/// A function of the module that may take arrays made dense: its name, whether it is a class's
/// constructor, its parameters, its body (statements, or an arrow's expression) and, for a
/// constructor, its dense fields.
struct Candidate<'a> {
    name: String,
    /// A class's constructor: where the class's node starts.
    ctor: Option<BytePos>,
    params: Vec<&'a Pat>,
    stmts: Option<&'a [Stmt]>,
    expr: Option<&'a Expr>,
    fields: Vec<(String, Ty)>,
}

impl Candidate<'_> {
    /// Its parameters that take arrays made dense, given the callees known so far.
    fn dense_params(&self, known: &DenseCallees) -> Vec<DenseParam> {
        let names: Vec<Option<String>> = self
            .params
            .iter()
            .map(|p| match p {
                Pat::Ident(id) => Some(id.id.sym.to_string()),
                _ => None,
            })
            .collect();
        let shadowed = |n: &str| names.iter().any(|p| p.as_deref() == Some(n)) || self.stmts.is_some_and(|s| declares(&s.to_vec(), n)) || self.expr.is_some_and(|e| declares(e, n));
        let places = Places { fields: &self.fields, known, shadowed: &shadowed };
        let mut out = Vec::new();
        for (index, p) in self.params.iter().enumerate() {
            let Pat::Ident(id) = p else { continue };
            let name = id.id.sym.as_str();
            // A default value or a pattern of another parameter may name it.
            if self.params.iter().enumerate().any(|(j, q)| j != index && !matches!(q, Pat::Ident(_)) && mentions(*q, name)) {
                continue;
            }
            let mut conds = Vec::new();
            let met = match (self.stmts, self.expr) {
                (Some(stmts), _) => first_use(stmts, name, &names, &places, &mut conds),
                (None, Some(e)) => places.store(e, name).map_or(Met::Used, Met::Stored),
                _ => Met::Nothing,
            };
            if let Met::Stored(kind) = met {
                out.push(DenseParam { index, kind, conds });
            }
        }
        out
    }
}

/// A function's parameters as patterns.
fn fn_pats(f: &Function) -> Vec<&Pat> {
    f.params.iter().map(|p| &p.pat).collect()
}

/// The constructor of the class `c` (`name`) as a candidate: a class that extends nothing, with a
/// constructor of plain parameters, none of them typed (a typed one is a gate, which converts the
/// argument and changes what a test of it sees).
fn class_candidate<'a>(name: &str, c: &'a Class, s: &Structs, param_ty: ParamTy) -> Option<Candidate<'a>> {
    if c.super_class.is_some() {
        return None;
    }
    let ctor = c.body.iter().find_map(|m| match m {
        ClassMember::Constructor(k) => Some(k),
        _ => None,
    })?;
    let mut params = Vec::new();
    for p in &ctor.params {
        match p {
            ParamOrTsParamProp::Param(Param { pat: Pat::Ident(id), .. }) if param_ty(id) != Ty::Dyn => return None,
            ParamOrTsParamProp::Param(p) => params.push(&p.pat),
            ParamOrTsParamProp::TsParamProp(_) => return None,
        }
    }
    let stmts = ctor.body.as_ref().map(|b| &b.stmts[..]);
    Some(Candidate { name: name.to_string(), ctor: Some(c.span.lo), params, stmts, expr: None, fields: s.dense_fields(c.span.lo) })
}

/// The module-level functions and classes whose parameters take arrays made dense (see the module
/// comment), from the module's statements and what `structs` knows of its classes.
pub(super) fn dense_callees(stmts: &[Stmt], s: &Structs, param_ty: ParamTy, layouts: bool) -> DenseCallees {
    let mut cands: Vec<Candidate> = Vec::new();
    // The module's classes by name, for `NewStruct` (the same rules as `cands`, below).
    let mut class_at: Vec<(String, BytePos)> = Vec::new();
    for st in stmts {
        match st {
            Stmt::Decl(Decl::Class(c)) => class_at.push((c.ident.sym.to_string(), c.class.span.lo)),
            Stmt::Decl(Decl::Var(v)) if v.kind != VarDeclKind::Var => {
                for d in &v.decls {
                    if let (Pat::Ident(id), Some(init)) = (&d.name, &d.init)
                        && let Expr::Class(c) = unparen(init)
                    {
                        class_at.push((id.id.sym.to_string(), c.class.span.lo));
                    }
                }
            }
            _ => {}
        }
    }
    for st in stmts {
        match st {
            Stmt::Decl(Decl::Fn(f)) if !f.function.is_async && !f.function.is_generator => {
                let stmts = f.function.body.as_ref().map(|b| &b.stmts[..]);
                cands.push(Candidate { name: f.ident.sym.to_string(), ctor: None, params: fn_pats(&f.function), stmts, expr: None, fields: Vec::new() });
            }
            Stmt::Decl(Decl::Class(c)) => cands.extend(class_candidate(c.ident.sym.as_str(), &c.class, s, param_ty)),
            Stmt::Decl(Decl::Var(v)) if v.kind != VarDeclKind::Var => {
                for d in &v.decls {
                    let (Pat::Ident(id), Some(init)) = (&d.name, &d.init) else { continue };
                    let name = id.id.sym.to_string();
                    match unparen(init) {
                        Expr::Arrow(a) if !a.is_async && !a.is_generator => {
                            let (stmts, expr) = match &*a.body {
                                ArrowFunctionBody::FunctionBody(b) => (Some(&b.stmts[..]), None),
                                ArrowFunctionBody::Expr(e) => (None, Some(&**e)),
                            };
                            cands.push(Candidate { name, ctor: None, params: a.params.iter().collect(), stmts, expr, fields: Vec::new() });
                        }
                        Expr::Fn(f) if !f.function.is_async && !f.function.is_generator => {
                            let stmts = f.function.body.as_ref().map(|b| &b.stmts[..]);
                            cands.push(Candidate { name, ctor: None, params: fn_pats(&f.function), stmts, expr: None, fields: Vec::new() });
                        }
                        Expr::Class(c) => cands.extend(class_candidate(&name, &c.class, s, param_ty)),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    // Not a binding the module's code writes (where no scope between has one of that name).
    if !cands.is_empty() || !class_at.is_empty() {
        let written = super::infer::module_writes(stmts);
        cands.retain(|c| !written.contains(&c.name));
        class_at.retain(|(n, _)| !written.contains(n));
    }
    // A name declared twice (a function and a class of one name cannot be told apart here).
    let mut seen: HashMap<&str, usize> = HashMap::new();
    for c in &cands {
        *seen.entry(c.name.as_str()).or_default() += 1;
    }
    let mut seen_classes: HashMap<&str, usize> = HashMap::new();
    for (n, _) in &class_at {
        *seen_classes.entry(n.as_str()).or_default() += 1;
    }
    let twice: Vec<String> = seen.into_iter().filter(|(_, n)| *n > 1).map(|(k, _)| k.to_string()).collect();
    let twice_classes: Vec<String> = seen_classes.into_iter().filter(|(_, n)| *n > 1).map(|(k, _)| k.to_string()).collect();
    cands.retain(|c| !twice.contains(&c.name));
    class_at.retain(|(n, _)| !twice.contains(n) && !twice_classes.contains(n) && cands.iter().all(|c| c.name != *n || c.ctor.is_some()));
    // Each round finds the flows through the callees the rounds before found, until none is new.
    let mut known = DenseCallees::default();
    for _ in 0..8 {
        let mut next = DenseCallees::default();
        for c in &cands {
            let found = c.dense_params(&known);
            if !found.is_empty() {
                let map = if c.ctor.is_some() { &mut next.news } else { &mut next.calls };
                map.insert(c.name.clone(), found);
            }
        }
        let same = next.calls == known.calls && next.news == known.news;
        known = next;
        if same {
            break;
        }
    }
    // Every class of the module, at any depth, by its node: what its own name calls (a constant
    // bound inside it to the class itself), given the callees found.
    let mut all = AllClasses { s, known: &known, param_ty, layouts, out: HashMap::new(), stores: HashMap::new(), direct: HashMap::new() };
    stmts.visit_with(&mut all);
    let (classes, stores, direct) = (all.out, all.stores, all.direct);
    known.classes = classes;
    known.stores = stores;
    known.direct = direct;
    known.class_at = class_at.into_iter().collect();
    known
}

/// Every class of the module, at any depth: its constructor's parameters that take arrays made
/// dense, by where its node starts; and what makes a class a `Direct` (`layouts`: the compile
/// gives classes their layouts), with its constructor's store paths.
struct AllClasses<'a> {
    s: &'a Structs,
    known: &'a DenseCallees,
    param_ty: ParamTy<'a>,
    layouts: bool,
    out: HashMap<BytePos, Vec<DenseParam>>,
    stores: HashMap<BytePos, Vec<StorePath>>,
    direct: HashMap<BytePos, Direct>,
}

impl Visit for AllClasses<'_> {
    fn visit_class(&mut self, c: &Class) {
        if let Some(cand) = class_candidate("", c, self.s, self.param_ty) {
            let found = cand.dense_params(self.known);
            if !found.is_empty() {
                self.out.insert(c.span.lo, found);
            }
        }
        if self.layouts
            && let Some(d) = direct_class(c, self.s)
        {
            let paths = class_store_paths(c, &d.fields, self.param_ty);
            if !paths.is_empty() {
                self.stores.insert(c.span.lo, paths);
            }
            self.direct.insert(c.span.lo, d);
        }
        c.visit_children_with(self);
    }
}

/// An array literal with no spread.
fn literal(e: &Expr) -> bool {
    matches!(unparen(e), Expr::Array(a) if a.elems.iter().all(|x| x.as_ref().is_none_or(|x| x.spread.is_none())))
}

impl Compiler {
    /// The arguments of a call of `callee` (`new`: a construction) that are made dense where they
    /// are made: their indices and kinds (see the module comment).
    pub(super) fn dense_args(&self, callee: &Expr, args: &[ExprOrSpread], new: bool) -> Vec<(usize, Ty)> {
        let Expr::Ident(id) = unparen(callee) else { return Vec::new() };
        let name = id.sym.as_str();
        let d = &self.structs.dense_callees;
        let params = match self.find(name) {
            // A class's own name inside it: that class, always.
            Some((l, _)) if new && l.class_of.is_some() => d.classes.get(&l.class_of.unwrap()),
            // The module's own binding: no local of that name between.
            Some((l, _)) if matches!(l.b, Binding::Slot(_)) && l.kind != Kind::Global => if new { d.news.get(name) } else { d.calls.get(name) },
            _ => None,
        };
        let Some(params) = params else { return Vec::new() };
        let truthy = |j: usize| match args.get(j) {
            Some(a) => self.const_truthy(&a.expr),
            None => Some(false),
        };
        params
            .iter()
            .filter(|p| p.conds.iter().all(|(j, t)| truthy(*j) == Some(*t)) && args.get(p.index).is_some_and(|a| literal(&a.expr)))
            .map(|p| (p.index, p.kind))
            .collect()
    }

    /// After the argument `i` of a call was made into `r`: `ToDense` when `dense` names it.
    pub(super) fn dense_arg(&mut self, dense: &[(usize, Ty)], i: usize, r: usize) -> R<()> {
        if let Some((_, k)) = dense.iter().find(|(j, _)| *j == i) {
            self.dense_store(r, Some(*k));
        }
        Ok(())
    }

    /// A `new` of `callee` with `args` that is a `NewStruct` (see `StorePath`): the constructor's
    /// function, its fields' arguments (four bits a field, in two words) and its dense fields, when
    /// the callee is a class (`Direct`) of at most `NEW_STRUCT_FIELDS` fields known at the call (as
    /// `dense_args` knows one) whose constructor's path, given the arguments' constant tests, only
    /// stores arguments the call gives into fields, and each string field it stores nothing into
    /// takes one of at most `NEW_STRUCT_FIELDS` arguments (`StructSite::strings`). `dense`: the arguments
    /// made dense where made already (their fields need not make them so again). Not in a
    /// generator or an async function, where the miss's code placed after the statement could
    /// hold a `yield` (`convert`), nor in a stub's own code.
    pub(super) fn new_struct_site(&self, callee: &Expr, args: &[ExprOrSpread], dense: &[(usize, Ty)]) -> Option<StructSite> {
        let f = self.fns.last()?;
        if f.generator || f.asynk || self.no_spec || self.conv_view {
            return None;
        }
        let Expr::Ident(id) = unparen(callee) else { return None };
        let name = id.sym.as_str();
        let d = &self.structs.dense_callees;
        let pos = match self.find(name) {
            // A class's own name inside it: that class, always.
            Some((l, _)) if l.class_of.is_some() => l.class_of?,
            // The module's own binding: no local of that name between.
            Some((l, _)) if matches!(l.b, Binding::Slot(_)) && l.kind != Kind::Global => *d.class_at.get(name)?,
            _ => return None,
        };
        // The class's layout (`Direct`).
        let direct = d.direct.get(&pos)?;
        let fields: &[(String, Option<Ty>)] = &direct.fields;
        let truthy = |j: usize| match args.get(j) {
            Some(a) => self.const_truthy(&a.expr),
            None => Some(false),
        };
        let path = d.stores.get(&pos)?.iter().find(|p| p.conds.iter().all(|(j, t)| truthy(*j) == Some(*t)))?;
        let nfields = fields.len();
        if nfields > tsundere_core::interp::NEW_STRUCT_FIELDS || path.stores.iter().any(|(_, p)| *p >= args.len() || *p >= tsundere_core::interp::NEW_STRUCT_FIELDS) {
            return None;
        }
        let dense_fields = self.structs.dense_fields(pos);
        // Every field takes no argument (its dense bits `NEW_STRUCT_NONE`) until a store names one.
        let none = tsundere_core::interp::NEW_STRUCT_NONE;
        let (mut map, mut bits) = (0u64, (0..nfields).fold(0u32, |b, j| b | none << (2 * j)));
        for &(field, p) in &path.stores {
            map |= (p as u64) << (4 * field);
            bits &= !(3 << (2 * field));
            let fname = &fields[field].0;
            if dense.iter().any(|(j, _)| *j == p) {
                continue;
            }
            match dense_fields.iter().find(|(n, _)| n == fname).map(|(_, k)| *k) {
                Some(Ty::F64) => bits |= 1 << (2 * field),
                Some(Ty::I32) => bits |= 2 << (2 * field),
                _ => {}
            }
        }
        // Each string field the path stores nothing into: its literal, an argument after the
        // call's own (`Direct::strings`), one for each field (an argument moves into one field).
        let mut strings = Vec::new();
        for (field, lit) in &direct.strings {
            if path.stores.iter().any(|(f, _)| f == field) {
                continue;
            }
            let at = args.len() + strings.len();
            if at >= tsundere_core::interp::NEW_STRUCT_FIELDS {
                return None;
            }
            map |= (at as u64) << (4 * field);
            bits &= !(3 << (2 * field));
            strings.push(lit.clone());
        }
        Some(StructSite { class: pos, map, bits, strings })
    }

    /// `NewStruct` of the window `w` with `n` arguments, the object in `save` (`new_struct_site`'s
    /// `site`); its miss is the `new` as written (`NewSelf`, `NewEnd`), placed after the statement
    /// as a converting read's stub is (`convert::flush_stubs`). The site's strings are loaded into
    /// registers of their own right after the arguments (the top of the temporaries, which the
    /// caller's mark frees with the window) and are arguments of the `NewStruct` only: the miss
    /// is the `new` of the `n` arguments, above which they are dead registers, as any temporary
    /// is once released (a frame built there overwrites them through `set`, a return releases
    /// them). Where they would not be at the window's top or past the registers a function has,
    /// the `new` as written.
    pub(super) fn new_struct(&mut self, w: usize, n: usize, save: usize, site: StructSite) -> R<()> {
        let StructSite { class, map, bits, strings } = site;
        if !strings.is_empty() {
            if self.mark() != w + 4 + n || w + 4 + n + strings.len() > MAX_REGS {
                self.construct_self(w, n, save);
                return Ok(());
            }
            let r = self.alloc(strings.len(), strings[0].span)?;
            for (k, lit) in strings.iter().enumerate() {
                self.expr_to(&Expr::Lit(Lit::Str(lit.clone())), r + k)?;
            }
        }
        let pos = self.emit(enc_abc(Op::NewStruct, w as u32, (n + strings.len()) as u32, save as u32));
        // A constructor compiled after this function (a hoisted declaration's `new`) is named once
        // it is (`fix_new_structs`).
        match self.struct_ctors.get(&class) {
            Some(ctor) => _ = self.emit(*ctor as u32),
            None => {
                self.f().struct_fixups.push((pos, class));
                self.emit(0);
            }
        }
        self.emit(map as u32);
        self.emit((map >> 32) as u32);
        self.emit(bits);
        self.emit(0);
        let back = self.here();
        let code = self.side_code(|c| {
            c.construct_self(w, n, save);
            Ok(())
        })?;
        self.f().stubs.push(Stub { code, miss: Patch::Struct(pos), back });
        Ok(())
    }

    /// Once every function is compiled: the `NewStruct`s that name a constructor compiled after
    /// them get its function; one whose class got no layout's values after all becomes a jump to
    /// its miss (the `new` as written), its other words jumps to the next.
    pub(super) fn fix_new_structs(&mut self) -> R<()> {
        let len = tsundere_core::opcode::len(Op::NewStruct);
        for (f, pc, class) in core::mem::take(&mut self.struct_fixups) {
            let ctor = self.struct_ctors.get(&class).copied();
            let code = &mut self.protos[f].code;
            match ctor {
                Some(ctor) => code[pc + 1] = ctor as u32,
                None => {
                    let miss = (pc + len) as isize + code[pc + len - 1] as i32 as isize;
                    code[pc] = tsundere_core::opcode::enc_j(Op::Jmp, (miss - (pc as isize + 1)) as i32);
                    for w in &mut code[pc + 1..pc + len] {
                        *w = tsundere_core::opcode::enc_j(Op::Jmp, 0);
                    }
                }
            }
        }
        Ok(())
    }
}
