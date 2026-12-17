//! Types for the locals that declare none (docs/language.md, "Inference"): a `let` / `const` of a
//! function (a register: no closure captures it) with no `f64` / `i32` of its own is compiled as one
//! when every value that flows into it is typed and, if one of them is a converted read, every
//! use of it is one that cannot tell the conversion. A module's own `const` (or a `let` nothing
//! writes) that a typed value initialises is typed the same (`infer_module_consts`). It never makes
//! an error: what it cannot type stays dynamic.
//!
//! **Flows** (`flow_kind`): a typed value (`ety`: a literal, typed arithmetic, a typed variable or
//! parameter, a typed call's result, a gate) is *exact*; a tree of guarded reads (`convert`), a
//! call whose result is a number (`Math.f(...)`, a typed method), or a branch narrowed by `typeof x
//! === "number"` is exact as well (its reads convert on a miss, and arithmetic on `+x` computes what
//! it computes on `x` for every number and for `undefined`); a *lone* read of a field or an
//! element is *converted*: the variable then holds `+x` where the text holds `x`, which differs for
//! `undefined` (a hole, an index past the end, a property a tuple lacks). `let x;` starts as
//! `undefined`: converted (NaN). Anything else is dynamic, and so is the variable. A variable's
//! type is the join of its flows' (`i32` < `f64`). Integer arithmetic no range keeps in int32 (a
//! step `x++` / `x += k` that no loop proves, `(y * w + x) * 4` of int32s) stays dynamic and is
//! computed by the generic instructions, an int32 while it fits (`Decided::numeric`): as fast as
//! an `i32` in the interpreter, and its keys stay int32s, where an `f64` would make them doubles.
//!
//! **Uses** (`Use`): a converted variable stays typed only if every use of it is *safe*, the same
//! for `x` and `+x` when `x` is a number or `undefined`:
//!
//! - an operand of `-`, `*`, `/`, `%`, `**`, a bitwise operator, unary `-` / `+` / `~` / `!`, `<`,
//!   `<=`, `>`, `>=` (with anything: `undefined` and NaN compare false alike);
//! - an operand of `+` whose other operand is a number (typed, a literal, a guarded read): with a
//!   string `+` concatenates; of `===`, `!==`, `==`, `!=` whose other operand is a number that
//!   cannot be a converted `undefined` itself (`undefined === undefined`, where NaN is not NaN);
//! - a test (`if`, a loop's, `?:`'s, `!`, `&&` / `||` in a test), the left of `||` anywhere (a
//!   truthy value is the same number either way), `void`, a discarded value;
//! - a place that converts whatever it is given: a typed variable, a typed array's element, a
//!   checked call's typed parameter, a typed result, a `Math.f` argument, an index read, another
//!   inferred variable (which is then converted too).
//!
//! Anything else exposes it and the variable stays dynamic, its reads exact: a call's argument, an
//! untyped property or element, a typed field or a dense array's element (predictions: the
//! object may be a plain one, which takes `undefined`), a key written (`NaN` is not `undefined`),
//! `??`, `typeof`, `=== undefined`, a template, a member of it, `return` from an untyped function,
//! `&&`'s value. An exact variable has no such limit.
//!
//! The decision is a fixpoint over the function's own code (`infer_locals`), before it is
//! compiled: the walk keeps the compiler's scopes as compiling does (with placeholder bindings),
//! so `ety`, the predictions and the counter proof answer as they will for the code; a round
//! assumes each candidate's type so far and joins its flows; a candidate only rises (`i32`, `f64`,
//! dynamic), so the rounds end. Nested functions are not walked: a local one names is a cell, no
//! candidate. Generators and async functions infer nothing. Inference is on for TypeScript
//! sources and for a bundler's tree, off for JavaScript text (the text path compiles the untyped
//! program).

use std::collections::{HashMap, HashSet};

use swc_common::Spanned;
use swc_ecma_ast::*;
use swc_ecma_visit::{Visit, VisitWith};

use super::expr::{const_num, unparen};
use super::patterns::bound_names;
use super::scope::{Binding, Kind, Local};
use super::stmt::erased;
use super::typed::{ETy, Ty, ann_ty, int_lit};
use super::{Body, Compiler, R};

/// A candidate's type so far: nothing seen, `i32`, `f64`, dynamic (a join is the larger).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Lat {
    Bot,
    I32,
    F64,
    Dyn,
}

impl Lat {
    /// The type a binding has while this is assumed: nothing seen yet is an `i32`, the narrowest.
    fn ty(self) -> Ty {
        match self {
            Lat::Bot | Lat::I32 => Ty::I32,
            Lat::F64 => Ty::F64,
            Lat::Dyn => Ty::Dyn,
        }
    }

    fn of(t: ETy) -> Lat {
        match t {
            ETy::Dyn => Lat::Dyn,
            ETy::F64 => Lat::F64,
            ETy::I32 => Lat::I32,
            ETy::Lit(n) => {
                if int_lit(n).is_some() {
                    Lat::I32
                } else {
                    Lat::F64
                }
            }
        }
    }
}

/// How a value is used (see the module comment).
#[derive(Clone, Copy, PartialEq)]
enum Use {
    Safe,
    Value,
    /// A key written (`a[x] = v`), or `===` / `!==` with a number: it tells a converted
    /// `undefined` (NaN) from the read one, but an int32 read's (`int_read`) conversion is its
    /// declaration's, and such a use leaves an `i32` candidate typed.
    Key,
    /// It flows into the candidate.
    Copy(usize),
}

/// A local the inference considers.
struct Cand {
    /// The type assumed this round, and the join of the flows met in it.
    ty: Lat,
    next: Lat,
    /// A step no loop proves.
    stepped: bool,
    /// Its value may be a converted read's: as assumed, and as met this round.
    conv: bool,
    next_conv: bool,
    /// A use this round that could tell a converted value.
    exposed: bool,
    /// A use as a key written this round (`Use::Key`).
    keyed: bool,
    /// The candidates its value flows into this round.
    copies: Vec<usize>,
    /// Its writes, the initialiser counted.
    writes: usize,
    /// Every flow into it is integer arithmetic (`int_valued`): as assumed, and as met this round.
    ints: bool,
    next_ints: bool,
}

/// What a walk keeps.
#[derive(Default)]
pub(super) struct Walk {
    cands: Vec<Cand>,
    /// Each candidate by the address of its `BindingIdent`.
    by_node: HashMap<usize, usize>,
    /// The rounds now leave integer arithmetic that is no `i32` generic (`w_settle`).
    ints: bool,
    /// The first walk, which only collects `wanted`.
    collecting: bool,
    /// The names read in arithmetic or a comparison that reads a property declared a number
    /// (`convert::num_prop`): such a tree converts each of its reads, so a parameter among them
    /// is worth converting once (`infer_locals`). A parameter read in generic arithmetic only is
    /// not: its conversion would be an instruction the generic code does not have.
    wanted: HashSet<String>,
}

/// What the inference decided for a local, by the address of its `BindingIdent`.
#[derive(Clone, Copy)]
pub(super) struct Decided {
    pub(super) ty: Ty,
    /// Dynamic, but always a number: integer arithmetic no range keeps in int32 (an unproved
    /// counter, `(y * w + x) * 4`), computed by the generic instructions, an int32 while it fits.
    pub(super) numeric: bool,
    /// Written once (its initialiser): its range is its initialiser's (`range_of`).
    pub(super) once: bool,
}

/// A placeholder register: a candidate's binding while the walk runs.
const PLACE: usize = 0xFFFF;

/// The address a candidate is known by.
fn node(id: &BindingIdent) -> usize {
    id as *const BindingIdent as usize
}

/// `typeof x === "number" ? x : ...`: the `x` its consequent is, read where the test said it is a
/// number (nothing runs between).
pub(super) fn narrowed(c: &CondExpr) -> Option<&Ident> {
    let Expr::Bin(b) = unparen(&c.test) else { return None };
    if !matches!(b.op, BinaryOp::EqEqEq | BinaryOp::EqEq) {
        return None;
    }
    fn typeof_of(e: &Expr) -> Option<&Ident> {
        match unparen(e) {
            Expr::Unary(u) if u.op == UnaryOp::TypeOf => match unparen(&u.arg) {
                Expr::Ident(id) => Some(id),
                _ => None,
            },
            _ => None,
        }
    }
    let is_number = |e: &Expr| matches!(unparen(e), Expr::Lit(Lit::Str(s)) if &*s.value == "number");
    let x = match (typeof_of(&b.left), typeof_of(&b.right)) {
        (Some(x), None) if is_number(&b.right) => x,
        (None, Some(x)) if is_number(&b.left) => x,
        _ => return None,
    };
    matches!(unparen(&c.cons), Expr::Ident(id) if id.sym == x.sym).then_some(x)
}

impl Compiler {
    /// Whether this compile infers types (see the module comment).
    pub(super) fn infers(&self) -> bool {
        self.infer_on
    }

    /// Decides the types of the function's locals (see the module comment), before its body is
    /// compiled: its parameters are declared; the result goes to `FnCtx::inferred`.
    pub(super) fn infer_locals(&mut self, body: &Body) -> R<()> {
        let Body::Block(stmts) = body else { return Ok(()) };
        if !self.infer_on || self.f().generator || self.f().asynk {
            return Ok(());
        }
        let saved = self.walk.take();
        self.walk = Some(Walk::default());
        let top = self.f().scopes.len();
        let base = self.f().scopes[top - 1].len();
        // A walk that decides nothing: which names converting trees read (`Walk::wanted`).
        self.walk.as_mut().unwrap().collecting = true;
        self.w_hoist(stmts);
        self.w_body(stmts);
        {
            let f = self.f();
            f.scopes.truncate(top);
            f.scopes[top - 1].truncate(base);
            f.proven.clear();
        }
        self.walk.as_mut().unwrap().collecting = false;
        // The parameters declared `number` (a hint) that live in registers and that a converting
        // tree reads: candidates too. What a call passes is a converted flow (`+x` where the text
        // has `x`), so one is typed only where no use can tell the conversion, and then converted
        // once, where the body starts.
        let params: Vec<(usize, usize)> = {
            let hinted: Vec<usize> = self.f().scopes[top - 1][..base]
                .iter()
                .enumerate()
                .filter(|(_, l)| l.kind == Kind::Param && matches!(l.b, Binding::Reg(_)) && l.ty == Ty::Dyn && l.pred == super::structs::Pred::Num)
                .map(|(i, _)| i)
                .collect();
            let wanted = &self.walk.as_ref().unwrap().wanted;
            let hinted: Vec<usize> = hinted.into_iter().filter(|i| wanted.contains(&self.fns.last().unwrap().scopes[top - 1][*i].name)).collect();
            let w = self.walk.as_mut().unwrap();
            hinted
                .into_iter()
                .map(|i| {
                    w.cands.push(Cand { ty: Lat::Bot, next: Lat::Bot, stepped: false, conv: false, next_conv: false, exposed: false, keyed: false, copies: Vec::new(), writes: 0, ints: true, next_ints: true });
                    (i, w.cands.len() - 1)
                })
                .collect()
        };
        // Every candidate rises at most three times; a bound past that ends the rounds anyway. The
        // rounds first find the types, then (`Walk::ints`) leave integer arithmetic no range keeps
        // in int32 generic, and find the types again.
        for round in 0..64 {
            {
                let w = self.walk.as_mut().unwrap();
                for c in &mut w.cands {
                    c.next = Lat::Bot;
                    c.stepped = false;
                    c.next_conv = false;
                    c.exposed = false;
                    c.keyed = false;
                    c.copies.clear();
                    c.writes = 0;
                    c.next_ints = true;
                }
            }
            for &(i, c) in &params {
                let cand = &mut self.w_cands()[c];
                cand.next = Lat::F64;
                cand.next_conv = true;
                cand.next_ints = false;
                cand.writes = 1;
                let ty = cand.ty.ty();
                let l = &mut self.f().scopes[top - 1][i];
                l.ty = ty;
                l.inf.cand = Some(c);
            }
            self.w_hoist(stmts);
            self.w_body(stmts);
            let f = self.f();
            f.scopes.truncate(top);
            f.scopes[top - 1].truncate(base);
            f.proven.clear();
            let changed = self.w_settle();
            if !changed {
                let w = self.walk.as_mut().unwrap();
                if w.ints {
                    break;
                }
                w.ints = true;
                continue;
            }
            if round == 63 {
                for c in &mut self.walk.as_mut().unwrap().cands {
                    c.ty = Lat::Dyn;
                }
            }
        }
        let w = self.walk.take().unwrap();
        self.walk = saved;
        // A parameter the rounds left an `f64`: its register holds the double from here on.
        for &(i, c) in &params {
            let typed = w.cands[c].ty == Lat::F64;
            let l = &mut self.f().scopes[top - 1][i];
            l.inf.cand = None;
            l.ty = if typed { Ty::F64 } else { Ty::Dyn };
            if let (true, Binding::Reg(r)) = (typed, l.b) {
                l.inf.inferred = true;
                self.emit(tsundere_core::opcode::enc_abc(tsundere_core::opcode::Op::ToF64, r as u32, r as u32, 0));
            }
        }
        let decided: HashMap<usize, Decided> = w
            .by_node
            .iter()
            .filter_map(|(at, i)| {
                let c = &w.cands[*i];
                let ty = c.ty.ty();
                // Dynamic for its integer arithmetic only: a number all the same.
                let numeric = c.ty == Lat::Dyn && c.next_ints && !c.conv;
                (c.ty != Lat::Bot && (c.ty != Lat::Dyn || numeric)).then_some((*at, Decided { ty, numeric, once: c.writes <= 1 }))
            })
            .collect();
        self.f().inferred = decided;
        Ok(())
    }

    /// The end of a round: each candidate's new type and conversion from its flows, then the
    /// uses that expose a converted one. Whether anything changed.
    fn w_settle(&mut self) -> bool {
        let w = self.walk.as_mut().unwrap();
        let n = w.cands.len();
        let ints_phase = w.ints;
        let mut ty: Vec<Lat> = w
            .cands
            .iter()
            .map(|c| match c.next.max(Lat::I32) {
                Lat::I32 if c.stepped => Lat::Dyn,
                // Integer arithmetic no range keeps in int32: generic (`Decided::numeric`).
                Lat::F64 if ints_phase && c.next_ints => Lat::Dyn,
                t => t,
            })
            .collect();
        // A candidate seen in no flow at all (none: every one has its initialiser or `undefined`).
        for (i, c) in w.cands.iter().enumerate() {
            if c.next == Lat::Bot {
                ty[i] = Lat::Dyn;
            }
        }
        // A converted value copied into another converts it too.
        let mut conv: Vec<bool> = w.cands.iter().map(|c| c.next_conv).collect();
        loop {
            let mut more = false;
            for i in 0..n {
                if conv[i] {
                    for &d in &w.cands[i].copies {
                        if !conv[d] {
                            conv[d] = true;
                            more = true;
                        }
                    }
                }
            }
            if !more {
                break;
            }
        }
        // A converted candidate exposed, or copied into a dynamic one, is dynamic.
        loop {
            let mut more = false;
            for i in 0..n {
                if ty[i] != Lat::Dyn && conv[i] && (w.cands[i].exposed || (w.cands[i].keyed && ty[i] != Lat::I32) || w.cands[i].copies.iter().any(|&d| ty[d] == Lat::Dyn)) {
                    ty[i] = Lat::Dyn;
                    more = true;
                }
            }
            if !more {
                break;
            }
        }
        let mut changed = false;
        for (i, c) in w.cands.iter_mut().enumerate() {
            // Only up: a round assumed less than it found, or found what it assumed.
            let t = ty[i].max(c.ty);
            let v = conv[i] || c.conv;
            if t != c.ty || v != c.conv || c.ints != c.next_ints {
                changed = true;
            }
            c.ty = t;
            c.conv = v;
            c.ints = c.next_ints;
        }
        changed
    }

    // -----------------------------------------------------------------------------------------
    // Declarations: the scopes as compiling keeps them, with placeholder bindings.

    /// A placeholder local of the walk.
    fn w_local(&mut self, name: &str, ty: Ty, kind: Kind, ready: bool, cand: Option<usize>) {
        let mut l = Local { name: name.to_string(), b: Binding::Reg(PLACE), ty, ready, kind, from: None, pred: Default::default(), inf: Default::default(), class_of: None };
        l.inf.cand = cand;
        self.f().scopes.last_mut().unwrap().push(l);
    }

    /// The function's `var` names, declared for all of it (`vars`): never candidates.
    fn w_hoist(&mut self, stmts: &[Stmt]) {
        let mut v = Vars(Vec::new());
        stmts.visit_with(&mut v);
        for id in v.0 {
            if self.f().scopes.last().unwrap().iter().all(|l| l.name != id.sym.as_str()) {
                self.w_local(id.sym.as_str(), Ty::Dyn, Kind::Var, true, None);
            }
        }
    }

    /// A block's own statements, its declarations first.
    fn w_body(&mut self, stmts: &[Stmt]) {
        self.w_declare(stmts.iter());
        for s in stmts {
            self.w_stmt(s);
        }
    }

    fn w_block(&mut self, stmts: &[Stmt]) {
        self.f().scopes.push(Vec::new());
        self.w_body(stmts);
        self.f().scopes.pop();
    }

    /// The declarations of a block (`stmt::declarations`).
    fn w_declare<'s>(&mut self, stmts: impl Iterator<Item = &'s Stmt>) {
        self.w_declare_in(stmts, false);
    }

    /// `w_declare`; `clause`: a `switch`'s clauses, whose declarations a `case` can jump past
    /// (never typed: `switch`).
    fn w_declare_in<'s>(&mut self, stmts: impl Iterator<Item = &'s Stmt>, clause: bool) {
        for s in stmts {
            match s {
                Stmt::Decl(d) if erased(d) => {}
                Stmt::Decl(Decl::Fn(f)) => {
                    let pred = self.fn_pred(&f.function);
                    self.w_local(f.ident.sym.as_str(), Ty::Dyn, Kind::Function, true, None);
                    self.set_pred(f.ident.sym.as_str(), pred);
                }
                Stmt::Decl(Decl::Var(v)) if v.kind != VarDeclKind::Var => self.w_declare_vars(v, clause),
                Stmt::Decl(Decl::Class(c)) => {
                    self.w_local(c.ident.sym.as_str(), Ty::Dyn, Kind::Let, false, None);
                    let p = self.class_pred(&c.class);
                    self.set_pred(c.ident.sym.as_str(), p);
                }
                _ => {}
            }
        }
    }

    /// The bindings a `let` / `const` declares (`stmt::declare_vars`). `head`: a `for..of` /
    /// `for..in` head's, which takes values no rule types, or a `switch` clause's.
    fn w_declare_vars(&mut self, v: &VarDecl, head: bool) {
        let kind = if v.kind == VarDeclKind::Const { Kind::Const } else { Kind::Let };
        for d in &v.decls {
            match &d.name {
                Pat::Ident(id) => {
                    let name = id.id.sym.as_str();
                    let declared = ann_ty(id.type_ann.as_deref());
                    let declared = if declared == Ty::Dyn { self.table_ty(id.id.span.lo) } else { declared };
                    let candidate = declared == Ty::Dyn && !head && !self.f().captured.contains(name) && !(self.f().is_main() && self.f().scopes.len() == 1);
                    let cand = candidate.then(|| self.w_cand(id));
                    let (ty, numeric) = match cand {
                        Some(c) => {
                            let c = &self.walk.as_ref().unwrap().cands[c];
                            (c.ty.ty(), c.ty == Lat::Dyn && c.ints && !c.conv)
                        }
                        None => (declared, false),
                    };
                    self.w_local(name, ty, kind, false, cand);
                    // Dynamic for its integer arithmetic only, as compiling will know it.
                    if numeric {
                        self.f().scopes.last_mut().unwrap().last_mut().unwrap().inf.numeric = true;
                    }
                    let pred = self.binding_pred(&id.id, id.type_ann.as_deref(), d.init.as_deref(), true);
                    self.set_pred(name, pred);
                }
                pat => {
                    let mut names = Vec::new();
                    bound_names(pat, &mut names);
                    for n in names {
                        self.w_local(n.sym.as_str(), Ty::Dyn, kind, false, None);
                    }
                }
            }
        }
    }

    /// The candidate a binding is (made on its first walk).
    fn w_cand(&mut self, id: &BindingIdent) -> usize {
        let w = self.walk.as_mut().unwrap();
        let at = node(id);
        if let Some(&c) = w.by_node.get(&at) {
            return c;
        }
        w.cands.push(Cand { ty: Lat::Bot, next: Lat::Bot, stepped: false, conv: false, next_conv: false, exposed: false, keyed: false, copies: Vec::new(), writes: 0, ints: true, next_ints: true });
        w.by_node.insert(at, w.cands.len() - 1);
        w.cands.len() - 1
    }

    /// The candidate the name `name` is here, a binding of this function's.
    fn w_cand_of(&self, name: &str) -> Option<(usize, bool)> {
        match self.find(name)? {
            (l, true) => Some((l.inf.cand?, l.ready)),
            _ => None,
        }
    }

    fn w_cands(&mut self) -> &mut Vec<Cand> {
        &mut self.walk.as_mut().unwrap().cands
    }

    // -----------------------------------------------------------------------------------------
    // Statements

    fn w_stmt(&mut self, s: &Stmt) {
        match s {
            Stmt::Empty(_) | Stmt::Debugger(_) | Stmt::Break(_) | Stmt::Continue(_) => {}
            Stmt::Block(b) => self.w_block(&b.stmts),
            Stmt::Expr(e) => self.w_expr(&e.expr, Use::Safe),
            Stmt::Decl(d) if erased(d) => {}
            Stmt::Decl(Decl::Fn(_)) => {}
            Stmt::Decl(Decl::Var(v)) => self.w_var(v),
            Stmt::Decl(Decl::Class(c)) => {
                self.w_class(&c.class);
                self.set_ready(c.ident.sym.as_str());
            }
            Stmt::Return(r) => {
                if let Some(e) = &r.arg {
                    let u = if self.f().ret != Ty::Dyn { Use::Safe } else { Use::Value };
                    self.w_expr(e, u);
                }
            }
            Stmt::If(i) => {
                self.w_expr(&i.test, Use::Safe);
                self.w_stmt(&i.cons);
                if let Some(alt) = &i.alt {
                    self.w_stmt(alt);
                }
            }
            Stmt::While(w) => self.w_loop(None, Some(&w.test), None, &w.body),
            Stmt::DoWhile(d) => {
                self.w_stmt(&d.body);
                self.w_expr(&d.test, Use::Safe);
            }
            Stmt::For(f) => {
                self.f().scopes.push(Vec::new());
                let decl = match &f.init {
                    Some(VarDeclOrExpr::VarDecl(v)) => {
                        if v.kind != VarDeclKind::Var {
                            self.w_declare_vars(v, false);
                        }
                        self.w_var(v);
                        Some(&**v)
                    }
                    Some(VarDeclOrExpr::Expr(e)) => {
                        self.w_expr(e, Use::Safe);
                        None
                    }
                    None => None,
                };
                self.w_loop(decl, f.test.as_deref(), f.update.as_deref(), &f.body);
                self.f().scopes.pop();
            }
            Stmt::ForIn(f) => self.w_for_each(&f.left, &f.right, &f.body),
            Stmt::ForOf(f) => self.w_for_each(&f.left, &f.right, &f.body),
            Stmt::Switch(sw) => {
                // Compared with `===` against every case.
                let numeric = sw.cases.iter().all(|c| c.test.as_deref().is_none_or(|t| self.numeric(t)));
                let u = if numeric { Use::Safe } else { Use::Value };
                self.w_expr(&sw.discriminant, u);
                self.f().scopes.push(Vec::new());
                self.w_declare_in(sw.cases.iter().flat_map(|c| &c.cons), true);
                let disc = self.numeric(&sw.discriminant);
                for c in &sw.cases {
                    if let Some(t) = &c.test {
                        self.w_expr(t, if disc { Use::Safe } else { Use::Value });
                    }
                    for s in &c.cons {
                        self.w_stmt(s);
                    }
                }
                self.f().scopes.pop();
            }
            Stmt::Labeled(l) => self.w_stmt(&l.body),
            Stmt::Throw(t) => self.w_expr(&t.arg, Use::Value),
            Stmt::Try(t) => {
                self.w_block(&t.block.stmts);
                if let Some(h) = &t.handler {
                    self.f().scopes.push(Vec::new());
                    if let Some(p) = &h.param {
                        let mut names = Vec::new();
                        bound_names(p, &mut names);
                        for n in names {
                            self.w_local(n.sym.as_str(), Ty::Dyn, Kind::Catch, true, None);
                        }
                        self.w_sweep_pat(p);
                    }
                    self.w_body(&h.body.stmts);
                    self.f().scopes.pop();
                }
                if let Some(fin) = &t.finalizer {
                    self.w_block(&fin.stmts);
                }
            }
            other => self.w_sweep(other),
        }
    }

    /// A loop with a test at the bottom (`stmt::loop_`): its counters proved as compiling proves
    /// them, while its parts are walked.
    fn w_loop(&mut self, decl: Option<&VarDecl>, test: Option<&Expr>, update: Option<&Expr>, body: &Stmt) {
        let proved = test.map(|t| self.prove_counter(t, update, body, decl));
        self.w_stmt(body);
        if let Some(u) = update {
            self.w_expr(u, Use::Safe);
        }
        if let Some(t) = test {
            self.w_expr(t, Use::Safe);
        }
        if let Some(p) = proved {
            self.unprove(p);
        }
    }

    /// `for (left of / in right) body`: the head takes values no rule types.
    fn w_for_each(&mut self, left: &ForHead, right: &Expr, body: &Stmt) {
        self.f().scopes.push(Vec::new());
        match left {
            ForHead::VarDecl(v) if v.kind != VarDeclKind::Var => {
                self.w_declare_vars(v, true);
                for d in &v.decls {
                    let mut names = Vec::new();
                    bound_names(&d.name, &mut names);
                    for n in names {
                        self.set_ready(n.sym.as_str());
                    }
                }
            }
            ForHead::Pat(p) => self.w_sweep_pat(p),
            _ => {}
        }
        self.w_expr(right, Use::Value);
        self.w_stmt(body);
        self.f().scopes.pop();
    }

    /// A `let` / `const` / `var` statement where it stands: its initialisers.
    fn w_var(&mut self, v: &VarDecl) {
        for d in &v.decls {
            match &d.name {
                Pat::Ident(id) => {
                    let name = id.id.sym.as_str();
                    match self.w_cand_of(name).filter(|_| v.kind != VarDeclKind::Var) {
                        Some((c, _)) => {
                            match &d.init {
                                Some(e) => self.w_flow(c, e),
                                // `let x;` holds undefined: NaN, converted.
                                None => self.w_join(c, Lat::F64, true, false),
                            }
                            self.w_cands()[c].writes += 1;
                        }
                        None => {
                            if let Some(e) = &d.init {
                                let u = if self.var_ty(name) != Ty::Dyn { Use::Safe } else { Use::Value };
                                self.w_expr(e, u);
                            }
                        }
                    }
                    if v.kind != VarDeclKind::Var {
                        self.set_ready(name);
                    }
                }
                pat => {
                    if let Some(e) = &d.init {
                        self.w_expr(e, Use::Value);
                    }
                    self.w_sweep_pat(pat);
                    let mut names = Vec::new();
                    bound_names(pat, &mut names);
                    for n in names {
                        self.set_ready(n.sym.as_str());
                    }
                }
            }
        }
    }

    // -----------------------------------------------------------------------------------------
    // Flows

    /// Joins a flow into the candidate `c` (`int`: integer arithmetic, `int_valued`).
    fn w_join(&mut self, c: usize, t: Lat, conv: bool, int: bool) {
        let cand = &mut self.w_cands()[c];
        cand.next = cand.next.max(t);
        cand.next_conv |= conv;
        cand.next_ints &= int;
    }

    /// Whether `e` is integer arithmetic: `+`, `-`, `*` of int32 literals, `i32` values and
    /// candidates that are such, a bitwise operator's result, an `i32` call. Its value is an integer
    /// (as read, no conversion), which the generic instructions compute as an int32 while it fits
    /// (a bitwise operator's of two BigInts is a BigInt, which they compute too).
    fn int_valued(&mut self, e: &Expr) -> bool {
        if let Some(n) = self.num_of(e) {
            return int_lit(n).is_some();
        }
        use BinaryOp::*;
        match unparen(e) {
            Expr::Ident(id) => match self.find(id.sym.as_str()) {
                Some((l, true)) if l.inf.cand.is_some() => {
                    let c = l.inf.cand.unwrap();
                    self.walk.as_ref().unwrap().cands[c].ints
                }
                Some((l, _)) => l.ty == Ty::I32 || l.inf.numeric,
                None => false,
            },
            Expr::Bin(b) if matches!(b.op, Add | Sub | Mul) => self.int_valued(&b.left) && self.int_valued(&b.right),
            Expr::Bin(b) if matches!(b.op, BitAnd | BitOr | BitXor | LShift | RShift | ZeroFillRShift) => true,
            Expr::Unary(u) if u.op == UnaryOp::Minus => self.int_valued(&u.arg),
            Expr::Unary(u) if u.op == UnaryOp::Tilde => true,
            Expr::Cond(c) => self.int_valued(&c.cons) && self.int_valued(&c.alt),
            Expr::Seq(s) => self.int_valued(s.exprs.last().unwrap()),
            Expr::Assign(a) if a.op == AssignOp::Assign => self.int_valued(&a.right),
            e => {
                let was = core::mem::replace(&mut self.conv_view, false);
                let t = self.ety(e);
                self.conv_view = was;
                t == ETy::I32
            }
        }
    }

    /// The flow of `e` into the candidate `c` (see the module comment), and the uses in it.
    fn w_flow(&mut self, c: usize, e: &Expr) {
        match unparen(e) {
            Expr::Cond(cc) => {
                self.w_expr(&cc.test, Use::Safe);
                match narrowed(cc) {
                    Some(_) => {
                        self.w_join(c, Lat::F64, false, false);
                        self.w_expr(&cc.cons, Use::Safe);
                    }
                    None => self.w_flow(c, &cc.cons),
                }
                self.w_flow(c, &cc.alt);
            }
            Expr::Seq(s) => {
                let (last, first) = s.exprs.split_last().unwrap();
                for e in first {
                    self.w_expr(e, Use::Safe);
                }
                self.w_flow(c, last);
            }
            e => {
                let (t, conv) = self.flow_kind(e);
                let int = !conv && self.int_valued(e);
                self.w_join(c, t, conv, int);
                self.w_expr(e, Use::Copy(c));
            }
        }
    }

    /// The type of a flow and whether it converts (see the module comment).
    fn flow_kind(&mut self, e: &Expr) -> (Lat, bool) {
        let t = self.ety(e);
        if t != ETy::Dyn {
            return (Lat::of(t), false);
        }
        let was = core::mem::replace(&mut self.conv_view, true);
        let t = self.ety(e);
        let conv = t != ETy::Dyn && self.converting_read(e);
        self.conv_view = was;
        // A lone read of a place declared an int32 (`typed::int_read`) is an `i32`: what does not
        // bear the declaration out is `x | 0`.
        if conv && self.int_read(e) {
            return (Lat::I32, true);
        }
        (Lat::of(t), conv)
    }

    /// Whether `e`'s value may be a converted `undefined` or the read one: a candidate (which may be
    /// converted), a lone guarded read, either branch of a `?:`, a comma's last part.
    fn carries_conv(&self, e: &Expr) -> bool {
        match unparen(e) {
            Expr::Ident(id) => self.w_cand_of(id.sym.as_str()).is_some(),
            Expr::Cond(c) => self.carries_conv(&c.cons) || self.carries_conv(&c.alt),
            Expr::Seq(s) => self.carries_conv(s.exprs.last().unwrap()),
            Expr::Assign(a) if a.op == AssignOp::Assign => self.carries_conv(&a.right) || matches!(&a.left, AssignTarget::Simple(SimpleAssignTarget::Ident(id)) if self.w_cand_of(id.id.sym.as_str()).is_some()),
            e => self.converting_read(e),
        }
    }

    /// Whether `e` is a number to the rules of `+` and `===` (typed, a literal, a guarded read).
    fn numeric(&mut self, e: &Expr) -> bool {
        if self.ety(e) != ETy::Dyn {
            return true;
        }
        let was = core::mem::replace(&mut self.conv_view, true);
        let t = self.ety(e);
        self.conv_view = was;
        t != ETy::Dyn
    }

    // -----------------------------------------------------------------------------------------
    // Uses

    /// A read of the name `id` used as `u`.
    fn w_use(&mut self, id: &Ident, u: Use) {
        let Some((c, ready)) = self.w_cand_of(id.sym.as_str()) else { return };
        let cand = &mut self.w_cands()[c];
        if !ready {
            // Read in its dead zone: the read throws, and is no typed operand.
            cand.next = Lat::Dyn;
            return;
        }
        match u {
            Use::Safe => {}
            Use::Value => cand.exposed = true,
            Use::Key => cand.keyed = true,
            Use::Copy(d) => cand.copies.push(d),
        }
    }

    /// The uses in `e`, whose value is used as `u`.
    fn w_expr(&mut self, e: &Expr, u: Use) {
        let e = unparen(e);
        match e {
            Expr::Ident(id) => self.w_use(id, u),
            Expr::Lit(_) | Expr::This(_) | Expr::MetaProp(_) | Expr::Arrow(_) | Expr::Fn(_) => {}
            Expr::Bin(b) => self.w_bin(b, u),
            Expr::Unary(un) => match un.op {
                UnaryOp::TypeOf | UnaryOp::Delete => self.w_expr(&un.arg, Use::Value),
                _ => self.w_expr(&un.arg, Use::Safe),
            },
            Expr::Update(up) => self.w_update(up),
            Expr::Assign(a) => self.w_assign(a, u),
            Expr::Cond(c) => {
                self.w_expr(&c.test, Use::Safe);
                self.w_expr(&c.cons, u);
                self.w_expr(&c.alt, u);
            }
            Expr::Seq(s) => {
                let (last, first) = s.exprs.split_last().unwrap();
                for e in first {
                    self.w_expr(e, Use::Safe);
                }
                self.w_expr(last, u);
            }
            Expr::Call(c) => self.w_call(c),
            Expr::New(n) => {
                self.w_expr(&n.callee, Use::Value);
                for a in n.args.iter().flatten() {
                    self.w_expr(&a.expr, Use::Value);
                }
            }
            Expr::Member(m) => {
                self.w_expr(&m.obj, Use::Value);
                if let MemberProp::Computed(k) = &m.prop {
                    self.w_expr(&k.expr, Use::Safe);
                }
            }
            Expr::Array(a) => {
                for el in a.elems.iter().flatten() {
                    self.w_expr(&el.expr, Use::Value);
                }
            }
            Expr::Object(o) => {
                for p in &o.props {
                    match p {
                        PropOrSpread::Spread(s) => self.w_expr(&s.expr, Use::Value),
                        PropOrSpread::Prop(p) => match &**p {
                            Prop::Shorthand(id) => self.w_use(id, Use::Value),
                            Prop::KeyValue(kv) => {
                                if let PropName::Computed(k) = &kv.key {
                                    self.w_expr(&k.expr, Use::Value);
                                }
                                self.w_expr(&kv.value, Use::Value);
                            }
                            other => self.w_sweep(other),
                        },
                    }
                }
            }
            Expr::Tpl(t) => {
                for x in &t.exprs {
                    self.w_expr(x, Use::Value);
                }
            }
            Expr::Class(c) => self.w_class(&c.class),
            Expr::Yield(y) => {
                if let Some(a) = &y.arg {
                    self.w_expr(a, Use::Value);
                }
            }
            Expr::Await(a) => self.w_expr(&a.arg, Use::Value),
            other => self.w_sweep(other),
        }
    }

    fn w_bin(&mut self, b: &BinExpr, u: Use) {
        if self.walk.as_ref().unwrap().collecting {
            use BinaryOp::*;
            if matches!(b.op, Add | Sub | Mul | Div | Mod | Lt | LtEq | Gt | GtEq) && (self.has_num_prop(&b.left) || self.has_num_prop(&b.right)) {
                let mut names = Idents(Vec::new());
                b.visit_with(&mut names);
                self.walk.as_mut().unwrap().wanted.extend(names.0);
            }
        }
        use BinaryOp::*;
        match b.op {
            Add => {
                let (ln, rn) = (self.numeric(&b.left), self.numeric(&b.right));
                self.w_expr(&b.left, if rn { Use::Safe } else { Use::Value });
                self.w_expr(&b.right, if ln { Use::Safe } else { Use::Value });
            }
            // Equal to a number that cannot be a converted `undefined` itself (`undefined ===
            // undefined`, where NaN is not NaN).
            EqEq | NotEq | EqEqEq | NotEqEq => {
                let exact = |c: &mut Self, e: &Expr| c.numeric(e) && !c.carries_conv(e);
                let (ln, rn) = (exact(self, &b.left), exact(self, &b.right));
                // With a number that may be a converted one, a name's use is a key's (`Use::Key`):
                // it tells NaN from `undefined`, not an int32 read's 0.
                let (lnum, rnum) = (self.numeric(&b.left), self.numeric(&b.right));
                for (e, exact, num) in [(&b.left, rn, rnum), (&b.right, ln, lnum)] {
                    match unparen(e) {
                        _ if exact => self.w_expr(e, Use::Safe),
                        Expr::Ident(id) if num => self.w_use(id, Use::Key),
                        _ => self.w_expr(e, Use::Value),
                    }
                }
            }
            LogicalOr => {
                self.w_expr(&b.left, Use::Safe);
                self.w_expr(&b.right, u);
            }
            LogicalAnd => {
                self.w_expr(&b.left, u);
                self.w_expr(&b.right, u);
            }
            NullishCoalescing => {
                self.w_expr(&b.left, Use::Value);
                self.w_expr(&b.right, u);
            }
            In | InstanceOf => {
                self.w_expr(&b.left, Use::Value);
                self.w_expr(&b.right, Use::Value);
            }
            _ => {
                self.w_expr(&b.left, Use::Safe);
                self.w_expr(&b.right, Use::Safe);
            }
        }
    }

    /// `x++` / `x--`: a step of `x` (proved or not), read as a number.
    fn w_update(&mut self, up: &UpdateExpr) {
        match unparen(&up.arg) {
            Expr::Ident(id) => {
                let Some((c, ready)) = self.w_cand_of(id.sym.as_str()) else { return };
                let proved = self.proven(up.span, super::scope::Resolved::Reg(PLACE));
                let cand = &mut self.w_cands()[c];
                cand.writes += 1;
                if !ready {
                    cand.next = Lat::Dyn;
                } else if proved {
                    cand.next = cand.next.max(Lat::I32);
                } else if cand.ty <= Lat::I32 {
                    cand.stepped = true;
                    cand.next = cand.next.max(Lat::I32);
                } else {
                    cand.next = cand.next.max(Lat::F64);
                    cand.next_ints &= cand.ints;
                }
            }
            Expr::Member(m) => {
                self.w_expr(&m.obj, Use::Value);
                // A key written to: a property named `NaN` is not one named `undefined`.
                if let MemberProp::Computed(k) = &m.prop {
                    match unparen(&k.expr) {
                        Expr::Ident(id) => self.w_use(id, Use::Key),
                        k => self.w_expr(k, Use::Value),
                    }
                }
            }
            other => self.w_sweep(other),
        }
    }

    fn w_assign(&mut self, a: &AssignExpr, u: Use) {
        let op = match a.op {
            AssignOp::Assign => None,
            AssignOp::AddAssign => Some(BinaryOp::Add),
            AssignOp::SubAssign => Some(BinaryOp::Sub),
            AssignOp::MulAssign => Some(BinaryOp::Mul),
            AssignOp::DivAssign => Some(BinaryOp::Div),
            AssignOp::ModAssign => Some(BinaryOp::Mod),
            AssignOp::LShiftAssign => Some(BinaryOp::LShift),
            AssignOp::RShiftAssign => Some(BinaryOp::RShift),
            AssignOp::ZeroFillRShiftAssign => Some(BinaryOp::ZeroFillRShift),
            AssignOp::BitOrAssign => Some(BinaryOp::BitOr),
            AssignOp::BitXorAssign => Some(BinaryOp::BitXor),
            AssignOp::BitAndAssign => Some(BinaryOp::BitAnd),
            // `**=` and the logical assignments give no typed value (`typed`).
            AssignOp::ExpAssign => Some(BinaryOp::Exp),
            AssignOp::AndAssign | AssignOp::OrAssign | AssignOp::NullishAssign => {
                if let AssignTarget::Simple(SimpleAssignTarget::Ident(id)) = &a.left
                    && let Some((c, _)) = self.w_cand_of(id.id.sym.as_str())
                {
                    self.w_join(c, Lat::Dyn, false, false);
                    self.w_use(&id.id, Use::Value);
                } else {
                    self.w_sweep_target(&a.left);
                }
                self.w_expr(&a.right, Use::Value);
                return;
            }
        };
        match &a.left {
            AssignTarget::Simple(SimpleAssignTarget::Ident(id)) => {
                let name = id.id.sym.as_str();
                match self.w_cand_of(name) {
                    Some((c, ready)) => {
                        self.w_cands()[c].writes += 1;
                        if !ready {
                            self.w_join(c, Lat::Dyn, false, false);
                        }
                        match op {
                            None => self.w_flow(c, &a.right),
                            Some(BinaryOp::Exp) => {
                                self.w_join(c, Lat::Dyn, false, false);
                                self.w_expr(&a.right, Use::Safe);
                            }
                            Some(bop) => self.w_compound(c, a, bop),
                        }
                        // The assignment's value is the variable's new one.
                        match u {
                            Use::Safe => {}
                            u => self.w_use(&id.id, u),
                        }
                    }
                    None => {
                        let typed = self.var_ty(name) != Ty::Dyn;
                        let r = match op {
                            None | Some(BinaryOp::Add) if !typed => Use::Value,
                            _ => Use::Safe,
                        };
                        self.w_expr(&a.right, r);
                    }
                }
            }
            AssignTarget::Simple(SimpleAssignTarget::Member(m)) => {
                self.w_expr(&m.obj, Use::Value);
                if let MemberProp::Computed(k) = &m.prop {
                    match unparen(&k.expr) {
                        Expr::Ident(id) => self.w_use(id, Use::Key),
                        k => self.w_expr(k, Use::Value),
                    }
                }
                // A typed array converts what it is given; any other place (a typed field or a
                // dense array's element of an object that is not one) can be given it as it is.
                let typed = self.typed_member(m);
                let r = match op {
                    _ if u != Use::Safe => Use::Value,
                    None | Some(BinaryOp::Add) if !typed => Use::Value,
                    _ => Use::Safe,
                };
                self.w_expr(&a.right, r);
            }
            other => {
                self.w_sweep_target(other);
                self.w_expr(&a.right, Use::Value);
            }
        }
    }

    /// `x op= e` on the candidate `c`: the flow `x op e`.
    fn w_compound(&mut self, c: usize, a: &AssignExpr, bop: BinaryOp) {
        let proved = self.proven(a.span, super::scope::Resolved::Reg(PLACE));
        let step = matches!(bop, BinaryOp::Add | BinaryOp::Sub) && const_num(&a.right).and_then(int_lit).is_some();
        let assumed = self.w_cands()[c].ty;
        let ints = self.w_cands()[c].ints;
        if proved {
            self.w_join(c, Lat::I32, false, true);
        } else if step && assumed <= Lat::I32 {
            self.w_cands()[c].stepped = true;
            self.w_join(c, Lat::I32, false, ints);
        } else {
            let (rt, conv) = self.flow_kind(&a.right);
            let rt = match rt {
                Lat::Dyn => ETy::Dyn,
                Lat::F64 => ETy::F64,
                _ => ETy::I32,
            };
            let t = super::typed::bin_ty(bop, assumed.ty().into(), rt);
            let int = match bop {
                BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul => ints && !conv && self.int_valued(&a.right),
                BinaryOp::Div | BinaryOp::Mod | BinaryOp::Exp => false,
                _ => true,
            };
            self.w_join(c, Lat::of(t), false, int);
        }
        let u = if bop == BinaryOp::Add && assumed == Lat::Dyn { Use::Value } else { Use::Safe };
        self.w_expr(&a.right, u);
    }

    /// Whether a member write converts what it is given whatever the object is: an element of a
    /// typed array (a place declared with its class holds one). A typed field and a dense
    /// array's element are predictions: the object may be a plain one (TypeScript's types are
    /// structural, a parameter declared `f64[]` may be given a `number[]`), which takes `undefined`.
    fn typed_member(&self, m: &MemberExpr) -> bool {
        matches!((&m.prop, self.pred_of(&m.obj)), (MemberProp::Computed(_), super::structs::Pred::Typed(_)))
    }

    fn w_call(&mut self, c: &CallExpr) {
        if self.gate(c).is_some() {
            self.w_expr(&c.args[0].expr, Use::Safe);
            return;
        }
        let Callee::Expr(callee) = &c.callee else {
            for a in &c.args {
                self.w_expr(&a.expr, Use::Value);
            }
            return;
        };
        if let Some((_, sig)) = self.typed_callee(c) {
            let params = sig.params.clone();
            for (i, a) in c.args.iter().enumerate() {
                let typed = a.spread.is_none() && params.get(i).is_some_and(|t| *t != Ty::Dyn);
                self.w_expr(&a.expr, if typed { Use::Safe } else { Use::Value });
            }
            return;
        }
        let math = self.numeric_call(&Expr::Call(c.clone())).is_some() && matches!(unparen(callee), Expr::Member(m) if matches!(unparen(&m.obj), Expr::Ident(o) if o.sym == "Math"));
        match unparen(callee) {
            Expr::Member(m) => {
                self.w_expr(&m.obj, Use::Value);
                if let MemberProp::Computed(k) = &m.prop {
                    self.w_expr(&k.expr, Use::Safe);
                }
            }
            other => self.w_expr(other, Use::Value),
        }
        for a in &c.args {
            self.w_expr(&a.expr, if math { Use::Safe } else { Use::Value });
        }
    }

    /// A class this function evaluates: its heritage and computed keys (its members are functions
    /// of their own).
    fn w_class(&mut self, c: &Class) {
        if let Some(h) = &c.super_class {
            self.w_expr(h, Use::Value);
        }
        for m in &c.body {
            let key = match m {
                ClassMember::Method(m) => Some(&m.key),
                ClassMember::ClassProp(p) => Some(&p.key),
                _ => None,
            };
            if let Some(PropName::Computed(k)) = key {
                self.w_expr(&k.expr, Use::Value);
            }
        }
    }

    // -----------------------------------------------------------------------------------------
    // What the walk does not look into: every read of a candidate a use that exposes it, every
    // write a dynamic flow.

    fn w_sweep<T: VisitWith<Sweep>>(&mut self, node: &T) {
        let mut s = Sweep { reads: Vec::new(), writes: Vec::new() };
        node.visit_with(&mut s);
        self.w_swept(s);
    }

    fn w_sweep_pat(&mut self, p: &Pat) {
        let mut s = Sweep { reads: Vec::new(), writes: Vec::new() };
        let mut names = Vec::new();
        bound_names(p, &mut names);
        s.writes.extend(names.iter().map(|n| n.sym.to_string()));
        p.visit_with(&mut s);
        self.w_swept(s);
    }

    fn w_sweep_target(&mut self, t: &AssignTarget) {
        let mut s = Sweep { reads: Vec::new(), writes: Vec::new() };
        match t {
            AssignTarget::Simple(SimpleAssignTarget::Ident(id)) => s.writes.push(id.id.sym.to_string()),
            AssignTarget::Pat(p) => {
                let mut v = Idents(Vec::new());
                p.visit_with(&mut v);
                s.writes.extend(v.0);
            }
            _ => {}
        }
        t.visit_with(&mut s);
        self.w_swept(s);
    }

    fn w_swept(&mut self, s: Sweep) {
        let writes: HashSet<String> = s.writes.into_iter().collect();
        for name in &writes {
            if let Some((c, _)) = self.w_cand_of(name) {
                self.w_join(c, Lat::Dyn, false, false);
                self.w_cands()[c].writes += 1;
            }
        }
        for name in s.reads {
            if let Some((c, _)) = self.w_cand_of(&name) {
                self.w_cands()[c].exposed = true;
                self.w_cands()[c].next_conv |= false;
                // A read the walk does not follow may also be a flow it does not see.
                if writes.contains(&name) {
                    self.w_join(c, Lat::Dyn, false, false);
                }
            }
        }
    }
}

/// The names a construct the walk does not follow reads and writes (not inside nested functions:
/// a candidate is no name of theirs).
pub(super) struct Sweep {
    reads: Vec<String>,
    writes: Vec<String>,
}

impl Visit for Sweep {
    fn visit_ident(&mut self, id: &Ident) {
        self.reads.push(id.sym.to_string());
    }
    fn visit_assign_expr(&mut self, a: &AssignExpr) {
        match &a.left {
            AssignTarget::Simple(SimpleAssignTarget::Ident(id)) => self.writes.push(id.id.sym.to_string()),
            AssignTarget::Pat(p) => {
                let mut v = Idents(Vec::new());
                p.visit_with(&mut v);
                self.writes.extend(v.0);
            }
            _ => {}
        }
        a.visit_children_with(self);
    }
    fn visit_update_expr(&mut self, u: &UpdateExpr) {
        if let Expr::Ident(id) = unparen(&u.arg) {
            self.writes.push(id.sym.to_string());
        }
        u.visit_children_with(self);
    }
    fn visit_function(&mut self, _: &Function) {}
    fn visit_arrow_expr(&mut self, _: &ArrowExpr) {}
    fn visit_constructor(&mut self, _: &Constructor) {}
    fn visit_class_prop(&mut self, p: &ClassProp) {
        p.key.visit_with(self);
    }
    fn visit_private_prop(&mut self, _: &PrivateProp) {}
    fn visit_static_block(&mut self, _: &StaticBlock) {}
    fn visit_member_prop(&mut self, p: &MemberProp) {
        if let MemberProp::Computed(c) = p {
            c.visit_with(self);
        }
    }
    fn visit_prop_name(&mut self, p: &PropName) {
        if let PropName::Computed(c) = p {
            c.visit_with(self);
        }
    }
}

struct Idents(Vec<String>);

impl Visit for Idents {
    fn visit_ident(&mut self, id: &Ident) {
        self.0.push(id.sym.to_string());
    }
}

/// The module-level bindings the statements `stmts` write: each name with an assignment or an
/// update of it where no scope between binds a name of its own (a block's, a loop head's, a
/// `catch`'s, a function's parameters and declarations, its `var`s). A `let` / `const` statement
/// writes the names it declares once: only its initialisers count for those.
///
/// One walk for every name: the scopes the walk is inside count the names they bind, and a write
/// is the binding's when none of them binds its name. (Asking it name by name walks the module
/// once per name: quadratic in a bundle, whose top level declares thousands.)
pub(super) fn module_writes<'a>(stmts: impl IntoIterator<Item = &'a Stmt>) -> HashSet<String> {
    let mut w = Writes { bound: HashMap::new(), found: HashSet::new() };
    for s in stmts {
        match s {
            Stmt::Decl(Decl::Var(v)) if v.kind != VarDeclKind::Var => {
                let own = decl_names(v);
                for d in &v.decls {
                    w.inside(&own, |w| d.name.visit_with(w));
                    d.init.visit_with(&mut w);
                }
            }
            s => s.visit_with(&mut w),
        }
    }
    w.found
}

/// `module_writes`'s walk.
struct Writes {
    /// How many of the scopes the walk is inside bind each name.
    bound: HashMap<String, usize>,
    found: HashSet<String>,
}

impl Writes {
    fn write(&mut self, name: &str) {
        if self.bound.get(name).is_none_or(|n| *n == 0) && !self.found.contains(name) {
            self.found.insert(name.to_string());
        }
    }

    /// `visit` inside a scope that binds `names`.
    fn inside(&mut self, names: &[String], visit: impl FnOnce(&mut Self)) {
        for n in names {
            *self.bound.entry(n.clone()).or_default() += 1;
        }
        visit(self);
        for n in names {
            *self.bound.get_mut(n).expect("counted on the way in") -= 1;
        }
    }
}

fn pat_names(p: &Pat, out: &mut Vec<String>) {
    let mut names = Vec::new();
    bound_names(p, &mut names);
    out.extend(names.into_iter().map(|id| id.sym.to_string()));
}

/// The names a `let` / `const` / `var` declaration binds.
fn decl_names(v: &VarDecl) -> Vec<String> {
    let mut out = Vec::new();
    for d in &v.decls {
        pat_names(&d.name, &mut out);
    }
    out
}

/// The names a block's own statements bind (not its `var`s: those are its function's).
fn block_names(stmts: &[Stmt]) -> Vec<String> {
    let mut out = Vec::new();
    for s in stmts {
        match s {
            Stmt::Decl(Decl::Var(v)) if v.kind != VarDeclKind::Var => out.extend(decl_names(v)),
            Stmt::Decl(Decl::Fn(f)) => out.push(f.ident.sym.to_string()),
            Stmt::Decl(Decl::Class(c)) => out.push(c.ident.sym.to_string()),
            _ => {}
        }
    }
    out
}

/// The names a function binds: its parameters, its body's declarations and its `var`s.
fn fn_names(params: &[&Pat], body: Option<&[Stmt]>) -> Vec<String> {
    let mut out = Vec::new();
    for p in params {
        pat_names(p, &mut out);
    }
    if let Some(stmts) = body {
        out.extend(block_names(stmts));
        let mut v = Vars(Vec::new());
        stmts.visit_with(&mut v);
        out.extend(v.0.into_iter().map(|id| id.sym.to_string()));
    }
    out
}

impl Visit for Writes {
    fn visit_block_stmt(&mut self, b: &BlockStmt) {
        self.inside(&block_names(&b.stmts), |w| b.visit_children_with(w));
    }
    fn visit_for_stmt(&mut self, f: &ForStmt) {
        let names = match &f.init {
            Some(VarDeclOrExpr::VarDecl(v)) if v.kind != VarDeclKind::Var => decl_names(v),
            _ => Vec::new(),
        };
        self.inside(&names, |w| f.visit_children_with(w));
    }
    fn visit_for_of_stmt(&mut self, f: &ForOfStmt) {
        let names = match &f.left {
            ForHead::VarDecl(v) if v.kind != VarDeclKind::Var => decl_names(v),
            _ => Vec::new(),
        };
        self.inside(&names, |w| f.visit_children_with(w));
    }
    fn visit_for_in_stmt(&mut self, f: &ForInStmt) {
        let names = match &f.left {
            ForHead::VarDecl(v) if v.kind != VarDeclKind::Var => decl_names(v),
            _ => Vec::new(),
        };
        self.inside(&names, |w| f.visit_children_with(w));
    }
    fn visit_catch_clause(&mut self, c: &CatchClause) {
        let mut names = Vec::new();
        if let Some(p) = &c.param {
            pat_names(p, &mut names);
        }
        self.inside(&names, |w| c.visit_children_with(w));
    }
    fn visit_function(&mut self, f: &Function) {
        let params: Vec<&Pat> = f.params.iter().map(|p| &p.pat).collect();
        let names = fn_names(&params, f.body.as_ref().map(|b| &b.stmts[..]));
        self.inside(&names, |w| f.visit_children_with(w));
    }
    fn visit_arrow_expr(&mut self, a: &ArrowExpr) {
        let params: Vec<&Pat> = a.params.iter().collect();
        let body = match &*a.body {
            ArrowFunctionBody::FunctionBody(b) => Some(&b.stmts[..]),
            ArrowFunctionBody::Expr(_) => None,
        };
        let names = fn_names(&params, body);
        self.inside(&names, |w| a.visit_children_with(w));
    }
    fn visit_assign_expr(&mut self, a: &AssignExpr) {
        match &a.left {
            AssignTarget::Simple(SimpleAssignTarget::Ident(id)) => self.write(&id.id.sym),
            AssignTarget::Pat(p) => {
                let mut v = Idents(Vec::new());
                p.visit_with(&mut v);
                for n in &v.0 {
                    self.write(n);
                }
            }
            _ => {}
        }
        a.visit_children_with(self);
    }
    fn visit_update_expr(&mut self, u: &UpdateExpr) {
        if let Expr::Ident(id) = unparen(&u.arg) {
            self.write(&id.sym);
        }
        u.visit_children_with(self);
    }
}

/// The `var` names of a function's own code (`vars::collect`).
struct Vars(Vec<Ident>);

impl Visit for Vars {
    fn visit_var_decl(&mut self, v: &VarDecl) {
        if v.kind == VarDeclKind::Var && !v.declare {
            for d in &v.decls {
                bound_names(&d.name, &mut self.0);
            }
        }
        v.visit_children_with(self);
    }
    fn visit_function(&mut self, _: &Function) {}
    fn visit_arrow_expr(&mut self, _: &ArrowExpr) {}
    fn visit_class(&mut self, _: &Class) {}
}

impl Compiler {
    /// The module's own constants a typed value initialises (a literal, typed arithmetic of
    /// literals and such constants): their slots typed, exact (see the module comment). Not one the
    /// module's own code reads before its declaration (the read throws, and is no typed operand).
    pub(super) fn infer_module_consts(&mut self, stmts: &[&Stmt]) {
        let mut before = Sweep { reads: Vec::new(), writes: Vec::new() };
        // What the module's code writes (`module`, which walked it once).
        let mut written: Option<HashSet<String>> = self.structs.module_written.clone();
        for s in stmts {
            if let Stmt::Decl(Decl::Var(v)) = s
                && v.kind != VarDeclKind::Var
                && !v.declare
            {
                for d in &v.decls {
                    let (Pat::Ident(id), Some(init)) = (&d.name, &d.init) else { continue };
                    let name = id.id.sym.as_str();
                    if before.reads.iter().any(|r| r == name) {
                        continue;
                    }
                    // A `let` no code of the module writes is a constant (a minifier makes a
                    // module's `const` a `let`).
                    if v.kind == VarDeclKind::Let && written.get_or_insert_with(|| module_writes(stmts.iter().copied())).contains(name) {
                        continue;
                    }
                    let Some((l, true)) = self.find(name) else { continue };
                    let Binding::Slot(slot) = l.b else { continue };
                    if l.ty != Ty::Dyn || l.from.is_some() || ann_ty(id.type_ann.as_deref()) != Ty::Dyn {
                        continue;
                    }
                    let ty = match self.ety(init) {
                        ETy::Dyn => continue,
                        t => Lat::of(t).ty(),
                    };
                    let range = self.range_of(init);
                    if let Some(l) = self.f().scopes[0].iter_mut().rev().find(|l| l.name == name) {
                        l.ty = ty;
                        l.inf.inferred = true;
                        l.inf.range = range;
                    }
                    let st = if ty == Ty::F64 { tsundere_core::SlotTy::F64 } else { tsundere_core::SlotTy::I32 };
                    self.slot_types.insert(slot, st);
                    self.structs.inferred += 1;
                }
            }
            s.visit_with(&mut before);
        }
    }

    /// `dst = e` for the inferred variable of type `want` (`infer`): `e` is a flow the inference
    /// accepted, compiled branch by branch: an exact one as any typed value (`texpr_to`), a
    /// converting tree with its reads converting (`convert`).
    pub(super) fn infer_to(&mut self, e: &Expr, dst: usize, want: Ty) -> R<()> {
        match unparen(e) {
            Expr::Cond(c) => return self.infer_cond(c, dst, want),
            Expr::Seq(s) => {
                let (last, first) = s.exprs.split_last().unwrap();
                for e in first {
                    self.position(e.span().lo);
                    self.discard(e)?;
                }
                self.position(last.span().lo);
                return self.infer_to(last, dst, want);
            }
            _ => {}
        }
        if self.ety(e) != ETy::Dyn {
            return self.texpr_to(e, dst, want, "an inferred variable", &[]);
        }
        // An int32 read alone into an `i32` (`typed::int_read`): the read, then `x | 0`.
        if want == Ty::I32 && self.int_read(e) {
            return self.int_read_to(e, dst);
        }
        let was = core::mem::replace(&mut self.conv_view, true);
        let r = if self.ety(e) != ETy::Dyn {
            self.texpr_to(e, dst, want, "an inferred variable", &[])
        } else {
            // Not a flow the inference accepts: the value converted, so the register holds its
            // type whatever happens (never reached by a decision of `infer_locals`).
            self.conv_view = false;
            debug_assert!(false, "tsun: internal error: an inferred variable given a dynamic value");
            let m = self.mark();
            let r = self.expr_any(e);
            if let Ok(x) = r {
                let o = if want == Ty::F64 { tsundere_core::opcode::Op::ToF64 } else { tsundere_core::opcode::Op::ToI32 };
                self.emit(tsundere_core::opcode::enc_abc(o, dst as u32, x as u32, 0));
            }
            self.release(m);
            r.map(|_| ())
        };
        self.conv_view = was;
        r
    }

    /// `dst = c ? a : b` for an inferred variable: each branch a flow of its own; a branch the test
    /// says is a number (`narrowed`) converted, which changes no number.
    fn infer_cond(&mut self, c: &CondExpr, dst: usize, want: Ty) -> R<()> {
        use tsundere_core::opcode::{Op, enc_abc};
        let m = self.mark();
        let t = if self.is_local_reg(dst) { self.alloc(1, c.span)? } else { dst };
        let jf = self.cond(&c.test, false)?;
        match narrowed(c) {
            Some(_) => {
                let x = self.expr_any(&c.cons)?;
                let o = if want == Ty::F64 { Op::ToF64 } else { Op::ToI32 };
                self.emit(enc_abc(o, t as u32, x as u32, 0));
            }
            None => self.infer_to(&c.cons, t, want)?,
        }
        let j = self.jmp();
        let here = self.here();
        self.patch_all(jf, here)?;
        self.infer_to(&c.alt, t, want)?;
        let here = self.here();
        self.patch(j, here)?;
        self.mov(dst, t);
        self.release(m);
        Ok(())
    }
}
