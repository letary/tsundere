//! The range proof for an `i32` loop counter, the one `i32` result of a step proved without a wrap
//! (see `typed`). `prove_counter` runs before a loop is compiled and records the steps it proves;
//! the code generators ask `proven` before they emit an unchecked `i32` step; `loop_` drops the
//! records when the loop is compiled, and gives the counter back the range it had.
//!
//! A counter `i` is a register of the function (no closure writes it) of type `i32` (declared or
//! inferred, `infer`), tested by a conjunct `i < E`, `i <= E`, `i > E` or `i >= E` (or the same
//! with the sides swapped) whose bound `E` has a known range (`range_of`: an `i32`, a literal, a
//! `length`, a constant made from them, `n - 1`), and stepped by `i++` / `i += k` upward (`--`,
//! `-= k` downward), `k` a positive int32 literal. Each step runs at most once per passed test,
//! so it cannot leave the int32 range when, with `hi` / `lo` the bound's extremes:
//!
//! | test | step | proved when |
//! |---|---|---|
//! | `i < E` | `+= k` | `hi + k - 1 <= 2^31 - 1` (any `i32` bound for `k = 1`) |
//! | `i <= E` | `+= k` | `hi + k <= 2^31 - 1` |
//! | `i > E` | `-= k` | `lo - k + 1 >= -2^31` |
//! | `i >= E` | `-= k` | `lo - k >= -2^31` |
//!
//! A `length` is below `tsundere_core::MAX_LENGTH` (2^31 - 2^16) for an array, a typed array and a
//! string, the engine's limit; for any other object it is what the program says, and a counter that
//! passes 2^31 - 1 behind such a bound is a RangeError at the step (`interp/typed.rs`), as an
//! overflowing proved step always is.
//!
//! While its loop is compiled a proved counter has a range (`Local::inf.range`): from its start
//! (the initialiser of a `for` head's declaration, else the int32 range) to the bound and the
//! step. `typed` proves sums and products of it in the int32 range with that (`i * 4 + 1`).
//!
//! The proof needs every write to the counter inside the loop (`Writes`). It is conservative by
//! construction: an assignment or update whose target it does not recognise as a plain name or a
//! member (a destructuring pattern, a logical assignment's target is a plain name or a member),
//! and a `for..in` / `for..of` head that is not a `let` / `const` declaration, count as a write
//! to every name; a `var` declaration with an initialiser writes the names it binds (a `var` is
//! one binding for the whole function, `vars`). What it cannot see is a write by a node that is
//! none of these: a new expression or statement kind that assigns a binding must be added there.
//! It leaves out what cannot write the counter: a nested function (the counter is a register, so
//! no nested function names it: `Captures` would have made it a cell), and a block, a loop or a
//! `catch` that declares a binding of the counter's name, which its writes are to (a minifier
//! gives an inner loop's counter the outer one's name).
//!
//! The step is the loop's update or a statement of its body's own block, or one part of either
//! that is a comma expression: `a(), i++` runs its parts as `a(); i++;` does, which is what a
//! minifier makes of the statements.

use swc_common::Span;
use swc_ecma_ast::*;
use swc_ecma_visit::{Visit, VisitWith};

use super::Compiler;
use super::expr::{assigns_to, const_num, unparen};
use super::patterns::bound_names;
use super::scope::{Binding, Resolved};
use super::typed::{Ty, int_lit};

/// The operands of a chain of `&&`.
fn conjuncts<'a>(e: &'a Expr, out: &mut Vec<&'a Expr>) {
    match unparen(e) {
        Expr::Bin(b) if b.op == BinaryOp::LogicalAnd => {
            conjuncts(&b.left, out);
            conjuncts(&b.right, out);
        }
        e => out.push(e),
    }
}

/// `e` when it is a step of `name`: `name++` / `++name` / `name += k` (upward) or `name--` /
/// `name -= k`, `k` a positive int32 literal: its span, its direction and `k`.
fn step_of(e: &Expr, name: &str) -> Option<(Span, bool, i64)> {
    match unparen(e) {
        Expr::Update(u) if matches!(unparen(&u.arg), Expr::Ident(id) if id.sym.as_str() == name) => Some((u.span, u.op == UpdateOp::PlusPlus, 1)),
        Expr::Assign(a) if matches!(&a.left, AssignTarget::Simple(SimpleAssignTarget::Ident(id)) if id.id.sym.as_str() == name) => {
            let up = match a.op {
                AssignOp::AddAssign => true,
                AssignOp::SubAssign => false,
                _ => return None,
            };
            let k = const_num(&a.right).and_then(int_lit).filter(|k| *k >= 1)?;
            Some((a.span, up, k as i64))
        }
        _ => None,
    }
}

/// Whether a write to `target` can write the variable `name`: a plain name writes that name, a
/// member writes no variable, any other form (a destructuring pattern, a parenthesised or
/// type-asserted target, forms that do not exist yet) is taken to write every name.
fn target_writes(target: &AssignTarget, name: &str) -> bool {
    match target {
        AssignTarget::Simple(SimpleAssignTarget::Ident(id)) => id.id.sym.as_str() == name,
        AssignTarget::Simple(SimpleAssignTarget::Member(_)) => false,
        _ => true,
    }
}

/// Whether a `for..in` / `for..of` head assigns an existing binding each iteration: anything but
/// a `let` / `const` declaration, which makes new ones.
fn head_writes(h: &ForHead) -> bool {
    !matches!(h, ForHead::VarDecl(v) if v.kind != VarDeclKind::Var)
}

/// Whether the binding pattern `p` binds `name`.
fn binds(p: &Pat, name: &str) -> bool {
    let mut names = Vec::new();
    bound_names(p, &mut names);
    names.iter().any(|id| id.sym == name)
}

/// Whether a `let` / `const` declaration binds `name`.
fn lexical_binds(v: &VarDecl, name: &str) -> bool {
    v.kind != VarDeclKind::Var && v.decls.iter().any(|d| binds(&d.name, name))
}

/// Whether a block's own statements declare a binding of `name` for the whole block: a `let`, a
/// `const`, a class or a function (a block's function is the block's in strict code).
fn block_binds(stmts: &[Stmt], name: &str) -> bool {
    stmts.iter().any(|s| match s {
        Stmt::Decl(Decl::Var(v)) => lexical_binds(v, name),
        Stmt::Decl(Decl::Fn(f)) => f.ident.sym == name,
        Stmt::Decl(Decl::Class(c)) => c.ident.sym == name,
        _ => false,
    })
}

/// The parts of `e` that run one after another as statements would: a comma expression's, each.
fn parts<'a>(e: &'a Expr, out: &mut Vec<&'a Expr>) {
    match unparen(e) {
        Expr::Seq(s) => s.exprs.iter().for_each(|e| parts(e, out)),
        e => out.push(e),
    }
}

/// Every node that can assign the counter `name`, at any depth of the function's own code, but
/// for a scope that has a binding of its own of that name (see the module comment).
struct Writes<'a> {
    name: &'a str,
    sites: Vec<Span>,
}

impl Visit for Writes<'_> {
    // The scopes whose writes of the name are to a binding of their own.
    fn visit_block_stmt(&mut self, n: &BlockStmt) {
        if !block_binds(&n.stmts, self.name) {
            n.visit_children_with(self);
        }
    }

    fn visit_for_stmt(&mut self, n: &ForStmt) {
        if !matches!(&n.init, Some(VarDeclOrExpr::VarDecl(v)) if lexical_binds(v, self.name)) {
            n.visit_children_with(self);
        }
    }

    fn visit_catch_clause(&mut self, n: &CatchClause) {
        if !n.param.as_ref().is_some_and(|p| binds(p, self.name)) {
            n.visit_children_with(self);
        }
    }

    // The nested functions: their code never names the counter, a register.
    fn visit_function(&mut self, _: &Function) {}

    fn visit_arrow_expr(&mut self, _: &ArrowExpr) {}

    fn visit_constructor(&mut self, n: &Constructor) {
        n.key.visit_with(self);
    }

    fn visit_class_prop(&mut self, n: &ClassProp) {
        n.key.visit_with(self);
    }

    fn visit_private_prop(&mut self, _: &PrivateProp) {}

    fn visit_static_block(&mut self, _: &StaticBlock) {}

    fn visit_update_expr(&mut self, n: &UpdateExpr) {
        let writes = match unparen(&n.arg) {
            Expr::Ident(id) => id.sym.as_str() == self.name,
            Expr::Member(_) => false,
            _ => true,
        };
        if writes {
            self.sites.push(n.span);
        }
        n.visit_children_with(self);
    }

    fn visit_assign_expr(&mut self, n: &AssignExpr) {
        if target_writes(&n.left, self.name) {
            self.sites.push(n.span);
        }
        n.visit_children_with(self);
    }

    fn visit_for_of_stmt(&mut self, n: &ForOfStmt) {
        if matches!(&n.left, ForHead::VarDecl(v) if lexical_binds(v, self.name)) {
            return;
        }
        if head_writes(&n.left) {
            self.sites.push(n.span);
        }
        n.visit_children_with(self);
    }

    fn visit_for_in_stmt(&mut self, n: &ForInStmt) {
        if matches!(&n.left, ForHead::VarDecl(v) if lexical_binds(v, self.name)) {
            return;
        }
        if head_writes(&n.left) {
            self.sites.push(n.span);
        }
        n.visit_children_with(self);
    }

    fn visit_var_decl(&mut self, n: &VarDecl) {
        if n.kind == VarDeclKind::Var
            && n.decls.iter().any(|d| d.init.is_some() && binds(&d.name, self.name))
        {
            self.sites.push(n.span);
        }
        n.visit_children_with(self);
    }
}

/// What `prove_counter` recorded for one loop, for `unprove`: the steps it proved, and each
/// counter's name with the range it had before.
#[derive(Default)]
pub(super) struct Proved {
    steps: Vec<Span>,
    ranges: Vec<(String, Option<(i64, i64)>)>,
}

impl Compiler {
    /// Whether the counter step at `span` on the variable at `loc` is proven (`prove_counter`).
    pub(super) fn proven(&self, span: Span, loc: Resolved) -> bool {
        matches!(loc, Resolved::Reg(r) if self.fns.last().unwrap().proven.get(&span) == Some(&r))
    }

    /// The range proof for `i32` loop counters (see the module comment). `head`: the declarations of
    /// a `for` head, whose initialisers are the counters' starts. Records each step it proves in
    /// `proven` and gives the counter its range; `unprove` undoes both once the loop is compiled.
    pub(super) fn prove_counter(&mut self, test: &Expr, update: Option<&Expr>, body: &Stmt, head: Option<&VarDecl>) -> Proved {
        use BinaryOp::*;
        let mut proved = Proved::default();
        let mut tests = Vec::new();
        conjuncts(test, &mut tests);
        for t in tests {
            let Expr::Bin(b) = t else { continue };
            if !matches!(b.op, Lt | LtEq | Gt | GtEq) {
                continue;
            }
            // The counter on the left: `E > i` is `i < E`.
            let is_reg_i32 = |c: &Self, e: &Expr| match unparen(e) {
                Expr::Ident(id) => matches!(c.find(id.sym.as_str()), Some((l, true)) if matches!(l.b, Binding::Reg(_)) && l.ty == Ty::I32),
                _ => false,
            };
            let (counter, bound, op) = if is_reg_i32(self, &b.left) {
                (&*b.left, &*b.right, b.op)
            } else if is_reg_i32(self, &b.right) {
                let flipped = match b.op {
                    Lt => Gt,
                    LtEq => GtEq,
                    Gt => Lt,
                    _ => LtEq,
                };
                (&*b.right, &*b.left, flipped)
            } else {
                continue;
            };
            let Expr::Ident(id) = unparen(counter) else { continue };
            let name = id.sym.as_str();
            let Some((l, true)) = self.find(name) else { continue };
            let Binding::Reg(r) = l.b else { continue };
            let Some((lo, hi)) = self.range_of(bound) else { continue };
            if assigns_to(test, name) {
                continue;
            }
            let mut w = Writes { name, sites: Vec::new() };
            if let Some(u) = update {
                u.visit_with(&mut w);
            }
            body.visit_with(&mut w);
            let [site] = w.sites[..] else { continue };
            let tops: Vec<&Expr> = match body {
                Stmt::Block(blk) => blk
                    .stmts
                    .iter()
                    .filter_map(|s| match s {
                        Stmt::Expr(e) => Some(&*e.expr),
                        _ => None,
                    })
                    .collect(),
                Stmt::Expr(e) => vec![&*e.expr],
                _ => Vec::new(),
            };
            let mut steps = Vec::new();
            for e in update.into_iter().chain(tops) {
                parts(e, &mut steps);
            }
            let Some((_, up, k)) = steps.into_iter().filter_map(|e| step_of(e, name)).find(|(span, _, _)| *span == site) else { continue };
            let (min, max) = (i32::MIN as i64, i32::MAX as i64);
            let ok = match (op, up) {
                (Lt, true) => hi + k - 1 <= max,
                (LtEq, true) => hi + k <= max,
                (Gt, false) => lo - k + 1 >= min,
                (GtEq, false) => lo - k >= min,
                _ => false,
            };
            if !ok {
                continue;
            }
            // Its values in the loop: from where it starts to past the bound by the step.
            let start = head
                .and_then(|h| h.decls.iter().find(|d| matches!(&d.name, Pat::Ident(b) if b.id.sym.as_str() == name)))
                .and_then(|d| d.init.as_deref())
                .and_then(|e| self.range_of(e))
                .filter(|r| super::typed::fits_i32(*r))
                .unwrap_or(super::typed::I32_RANGE);
            let range = match op {
                Lt => (start.0, (hi + k - 1).max(start.1)),
                LtEq => (start.0, (hi + k).max(start.1)),
                Gt => ((lo - k + 1).min(start.0), start.1),
                _ => ((lo - k).min(start.0), start.1),
            };
            let range = (range.0.max(min), range.1.min(max));
            self.f().proven.insert(site, r);
            proved.steps.push(site);
            let scopes = &mut self.fns.last_mut().unwrap().scopes;
            if let Some(l) = scopes.iter_mut().rev().find_map(|s| s.iter_mut().rev().find(|l| l.name == name)) {
                proved.ranges.push((name.to_string(), l.inf.range));
                l.inf.range = Some(range);
            }
        }
        proved
    }

    /// Drops what `prove_counter` recorded for a loop that has been compiled.
    pub(super) fn unprove(&mut self, p: Proved) {
        let f = self.fns.last_mut().unwrap();
        for span in p.steps {
            f.proven.remove(&span);
        }
        for (name, old) in p.ranges.into_iter().rev() {
            if let Some(l) = f.scopes.iter_mut().rev().find_map(|s| s.iter_mut().rev().find(|l| l.name == name)) {
                l.inf.range = old;
            }
        }
    }
}
