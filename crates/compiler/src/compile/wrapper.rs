//! A bundle that is one function called on the spot, `(() => { ... })()`: what bundlers emit to
//! keep a script's names out of the global scope. Its body is compiled as the module's top
//! level instead of as a function.
//!
//! The reason is the register file: a function's locals are registers, at most 250 of them, and
//! such a wrapper holds every top-level name of a whole program (thousands). The module's top
//! level has no such limit: its declarations are module slots. Nothing a program can observe
//! changes: an arrow has no `this` or `arguments` of its own, the wrapper is the only statement,
//! so its scope is the module's in all but name, and its value is dropped. A `return` at the
//! wrapper's own level would have ended it, which the top level cannot do, so a wrapper with one
//! is left as it is.

use swc_ecma_ast::*;
use swc_ecma_visit::{Visit, VisitWith};

/// The statements to compile as the top level: the wrapper's body when `stmts` is such a
/// wrapper (after directives like `"use strict"`), else `stmts`.
pub(super) fn unwrapped(stmts: Vec<Stmt>) -> Vec<Stmt> {
    let directives = stmts.iter().take_while(|s| is_directive(s)).count();
    let [Stmt::Expr(only)] = &stmts[directives..] else { return stmts };
    let Some(body) = wrapper_body(&only.expr) else { return stmts };
    let mut returns = Returns(false);
    body.visit_with(&mut returns);
    if returns.0 {
        return stmts;
    }
    let mut out: Vec<Stmt> = stmts[..directives].to_vec();
    out.extend(body.stmts.iter().cloned());
    out
}

fn is_directive(s: &Stmt) -> bool {
    matches!(s, Stmt::Expr(e) if matches!(&*e.expr, Expr::Lit(Lit::Str(_))))
}

fn unparen(mut e: &Expr) -> &Expr {
    while let Expr::Paren(p) = e {
        e = &p.expr;
    }
    e
}

/// The block of `(() => { ... })()`: an arrow that is not async, takes nothing and is given
/// nothing.
fn wrapper_body(e: &Expr) -> Option<&FunctionBody> {
    let Expr::Call(call) = unparen(e) else { return None };
    let Callee::Expr(callee) = &call.callee else { return None };
    let Expr::Arrow(arrow) = unparen(callee) else { return None };
    if !call.args.is_empty() || !arrow.params.is_empty() || arrow.is_async || arrow.is_generator {
        return None;
    }
    match &*arrow.body {
        ArrowFunctionBody::FunctionBody(b) => Some(b),
        ArrowFunctionBody::Expr(_) => None,
    }
}

/// Whether a block has a `return` of its own (not one of a function inside it).
struct Returns(bool);

impl Visit for Returns {
    fn visit_return_stmt(&mut self, _: &ReturnStmt) {
        self.0 = true;
    }
    fn visit_function(&mut self, _: &Function) {}
    fn visit_arrow_expr(&mut self, _: &ArrowExpr) {}
    fn visit_constructor(&mut self, _: &Constructor) {}
    fn visit_getter_prop(&mut self, _: &GetterProp) {}
    fn visit_setter_prop(&mut self, _: &SetterProp) {}
    fn visit_static_block(&mut self, _: &StaticBlock) {}
}
