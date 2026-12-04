//! Arrays made dense where they are made (ARCHITECTURE.md, "Dense arrays", "Dense where made"): an
//! array literal passed to a function or a constructor that is known at the call and stores the
//! parameter into a place declared `f64[]` / `i32[]` before anything else names it is made dense
//! right after the literal (`ToDense`), so the `ToDense` of that place finds it of its kind and
//! costs nothing, and compiled code makes such a literal dense at once (its values compiled numbers:
//! `codegen::dense_literal`, `dense_template`).
//!
//! - **The callee** is a module-level function (a declaration, or a `const` / `let` initialised
//!   with an arrow or a function expression) or a class that extends nothing (a declaration, or a
//!   `const` / `let` of a class expression), called by its name where no local of that name is
//!   between, and the module never assigns that name (`infer::writes_binding`): the function the
//!   call runs is the one read here. A call before the binding's declaration has run reads it in its
//!   dead zone and raises before any argument is made. Inside a class, the class expression's own
//!   name (a constant bound to the class itself: `let y = class Mat4 { ... }` calls `new Mat4(...)`
//!   in its methods) is that class, at any depth (`DenseCallees::classes`).
//! - **The flow**: on the path the call's constant arguments choose through the callee's tests of
//!   its parameters (`if (own)`, `if (!own)`), the first statement that names the parameter is its
//!   store into a dense place: in a constructor `this.f = p`, `f` a struct's reference field or a
//!   hinted class's field declared `f64[]` / `i32[]`; in any of them `new C(..., p, ...)` /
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

use std::collections::HashMap;

use swc_common::BytePos;
use swc_ecma_ast::*;
use swc_ecma_visit::{Visit, VisitWith};

use super::expr::unparen;
use super::scope::{Binding, Kind};
use super::structs::Structs;
use super::typed::Ty;
use super::{Compiler, R};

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
/// starts (`classes`: what a class expression's own name, bound inside it, calls).
#[derive(Default)]
pub(super) struct DenseCallees {
    pub(super) calls: HashMap<String, Vec<DenseParam>>,
    pub(super) news: HashMap<String, Vec<DenseParam>>,
    pub(super) classes: HashMap<BytePos, Vec<DenseParam>>,
}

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
/// constructor of plain parameters.
fn class_candidate<'a>(name: &str, c: &'a Class, s: &Structs) -> Option<Candidate<'a>> {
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
            ParamOrTsParamProp::Param(p) => params.push(&p.pat),
            ParamOrTsParamProp::TsParamProp(_) => return None,
        }
    }
    let stmts = ctor.body.as_ref().map(|b| &b.stmts[..]);
    Some(Candidate { name: name.to_string(), ctor: Some(c.span.lo), params, stmts, expr: None, fields: s.dense_fields(c.span.lo) })
}

/// The module-level functions and classes whose parameters take arrays made dense (see the module
/// comment), from the module's statements and what `structs` knows of its classes.
pub(super) fn dense_callees(stmts: &[Stmt], s: &Structs) -> DenseCallees {
    let mut cands: Vec<Candidate> = Vec::new();
    for st in stmts {
        match st {
            Stmt::Decl(Decl::Fn(f)) if !f.function.is_async && !f.function.is_generator => {
                let stmts = f.function.body.as_ref().map(|b| &b.stmts[..]);
                cands.push(Candidate { name: f.ident.sym.to_string(), ctor: None, params: fn_pats(&f.function), stmts, expr: None, fields: Vec::new() });
            }
            Stmt::Decl(Decl::Class(c)) => cands.extend(class_candidate(c.ident.sym.as_str(), &c.class, s)),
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
                        Expr::Class(c) => cands.extend(class_candidate(&name, &c.class, s)),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    // Not a binding the module's code writes (where no scope between has one of that name).
    cands.retain(|c| !stmts.iter().any(|st| super::infer::writes_binding(st, &c.name)));
    // A name declared twice (a function and a class of one name cannot be told apart here).
    let mut seen: HashMap<&str, usize> = HashMap::new();
    for c in &cands {
        *seen.entry(c.name.as_str()).or_default() += 1;
    }
    let twice: Vec<String> = seen.into_iter().filter(|(_, n)| *n > 1).map(|(k, _)| k.to_string()).collect();
    cands.retain(|c| !twice.contains(&c.name));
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
    let mut all = AllClasses { s, known: &known, out: HashMap::new() };
    stmts.visit_with(&mut all);
    known.classes = all.out;
    known
}

/// Every class of the module, at any depth: its constructor's parameters that take arrays made
/// dense, by where its node starts.
struct AllClasses<'a> {
    s: &'a Structs,
    known: &'a DenseCallees,
    out: HashMap<BytePos, Vec<DenseParam>>,
}

impl Visit for AllClasses<'_> {
    fn visit_class(&mut self, c: &Class) {
        if let Some(cand) = class_candidate("", c, self.s) {
            let found = cand.dense_params(self.known);
            if !found.is_empty() {
                self.out.insert(c.span.lo, found);
            }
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
}
