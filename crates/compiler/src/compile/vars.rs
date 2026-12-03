//! `var`: function-scoped, hoisted, initialised to undefined, redeclarable. It is in the language
//! for compiled library code, so it is made correct rather than fast.
//!
//! When a function's body starts (`body` at the top scope), every `var` name in it (in blocks,
//! loops and their heads, `try`, `switch`, labelled statements; not in nested functions) is
//! declared once in the function's scope (`Kind::Var`, ready from the start, so there is no dead
//! zone) and its register set to undefined: a register holds garbage until written, a cell and a
//! module slot start undefined. A name the function already has as a parameter keeps that
//! binding, as JS's does with a plain parameter list (with defaults, patterns or a rest, JS makes
//! the `var` a binding of its own, which is rejected). A `var` statement is then an assignment of its initialisers (`var_stmt`)
//! where it stands; one without an initialiser does nothing.
//!
//! What JS rejects is rejected: a `var` and a `let` / `const` / `class` of the same name in one
//! scope (`declare`), and a `var` inside the block of a `let` / `const` / `catch` binding of its
//! name, which it would have to pass on its way to the function (`check_var_target`). A `var`
//! cannot be typed (`f64` / `i32`): it is undefined until its initialiser runs, which an inner
//! function can observe. It never writes a typed binding either (a typed parameter it names).

use tsundere_core::opcode::{Op, enc_abc};
use swc_common::{Span, Spanned};
use swc_ecma_ast::*;

use super::patterns::{Mode, bound_names};
use super::scope::{Binding, Kind, Resolved};
use super::typed::{Ty, ann_ty};
use super::{Compiler, R};

/// The `var` names in `stmts`, outside nested functions, in order (with repeats).
fn collect(stmts: &[Stmt], out: &mut Vec<(Ident, Option<Span>)>) {
    for s in stmts {
        collect_stmt(s, out);
    }
}

/// `out` gets each name with the span of an `f64` / `i32` annotation on it, if there is one.
fn collect_decl(v: &VarDecl, out: &mut Vec<(Ident, Option<Span>)>) {
    if v.kind != VarDeclKind::Var || v.declare {
        return;
    }
    for d in &v.decls {
        let typed = match &d.name {
            Pat::Ident(id) if ann_ty(id.type_ann.as_deref()) != Ty::Dyn => Some(id.span()),
            _ => None,
        };
        let mut names = Vec::new();
        bound_names(&d.name, &mut names);
        out.extend(names.into_iter().map(|id| (id, typed)));
    }
}

fn collect_stmt(s: &Stmt, out: &mut Vec<(Ident, Option<Span>)>) {
    let head = |h: &ForHead, out: &mut Vec<(Ident, Option<Span>)>| {
        if let ForHead::VarDecl(v) = h {
            collect_decl(v, out);
        }
    };
    match s {
        Stmt::Decl(Decl::Var(v)) => collect_decl(v, out),
        Stmt::Block(b) => collect(&b.stmts, out),
        Stmt::If(i) => {
            collect_stmt(&i.cons, out);
            if let Some(alt) = &i.alt {
                collect_stmt(alt, out);
            }
        }
        Stmt::While(w) => collect_stmt(&w.body, out),
        Stmt::DoWhile(d) => collect_stmt(&d.body, out),
        Stmt::For(f) => {
            if let Some(VarDeclOrExpr::VarDecl(v)) = &f.init {
                collect_decl(v, out);
            }
            collect_stmt(&f.body, out);
        }
        Stmt::ForIn(f) => {
            head(&f.left, out);
            collect_stmt(&f.body, out);
        }
        Stmt::ForOf(f) => {
            head(&f.left, out);
            collect_stmt(&f.body, out);
        }
        Stmt::Labeled(l) => collect_stmt(&l.body, out),
        Stmt::Try(t) => {
            collect(&t.block.stmts, out);
            if let Some(h) = &t.handler {
                collect(&h.body.stmts, out);
            }
            if let Some(f) = &t.finalizer {
                collect(&f.stmts, out);
            }
        }
        Stmt::Switch(sw) => sw.cases.iter().for_each(|c| collect(&c.cons, out)),
        _ => {}
    }
}

impl Compiler {
    /// Declares the `var` names of a function body (see the module comment).
    pub(super) fn hoist_vars(&mut self, stmts: &[Stmt]) -> R<()> {
        let mut names = Vec::new();
        collect(stmts, &mut names);
        for (id, typed) in names {
            if let Some(span) = typed {
                return Err(self.err(span, "a `var` cannot be f64 / i32 (it is undefined until its initialiser runs): use `let`"));
            }
            // An entry of a bundler's table: declared untyped when the compile goes on (`table`).
            if let Some(from) = self.table_binding(&id) {
                let msg = "a `var` cannot be f64 / i32 (it is undefined until its initialiser runs): use `let`";
                self.type_note(id.span, msg, vec![from])?;
            }
            let name = id.sym.as_str();
            // A parameter, or a name an earlier `var` declared, is the binding already. With
            // defaults, patterns or a rest, JS gives the `var` a binding of its own (a closure in a
            // default keeps the parameter's): not supported.
            if self.f().scopes[0].iter().any(|l| l.name == name && l.kind == Kind::Param) {
                if !self.plain_params() {
                    return Err(self.err(id.span, &format!("a `var` named like the parameter `{name}` of a function with defaults, patterns or a rest parameter is not supported")));
                }
                continue;
            }
            if self.f().scopes[0].iter().any(|l| l.name == name && l.kind == Kind::Var) {
                continue;
            }
            if let Binding::Reg(r) = self.declare(name, Ty::Dyn, Kind::Var, false, id.span)? {
                self.emit(enc_abc(Op::LoadPrim, r as u32, 0, 0));
            }
        }
        Ok(())
    }

    /// Checks that the name a `var` statement writes resolves to its function's binding: not to a
    /// `let` / `const` / `catch` binding of a block around it, and not to a typed parameter.
    pub(super) fn check_var_target(&mut self, name: &str, span: Span) -> R<()> {
        match self.find(name) {
            Some((l, true)) if matches!(l.kind, Kind::Var | Kind::Param | Kind::Function) => {
                if l.ty != Ty::Dyn {
                    let (msg, blame) = (format!("`{name}` is {}: a `var` cannot write it", l.ty.name()), l.from.into_iter().collect());
                    return Err(self.type_error(span, &msg, blame));
                }
                Ok(())
            }
            _ => Err(self.err(span, &format!("`var {name}` is inside the scope of a `let` / `const` / `catch` binding of the same name"))),
        }
    }

    /// A `var` statement: its initialisers, assigned in order.
    pub(super) fn var_stmt(&mut self, v: &VarDecl) -> R<()> {
        for d in &v.decls {
            let Some(init) = &d.init else {
                let mut names = Vec::new();
                bound_names(&d.name, &mut names);
                for id in names {
                    self.check_var_target(id.sym.as_str(), id.span)?;
                }
                continue;
            };
            let Pat::Ident(id) = &d.name else {
                let m = self.mark();
                let src = self.alloc(1, d.span)?;
                self.expr_to(init, src)?;
                self.pattern(&d.name, src, Mode::Var)?;
                self.release(m);
                continue;
            };
            let name = id.id.sym.as_str();
            self.check_var_target(name, id.span())?;
            match self.resolve(name) {
                Some(Resolved::Reg(r)) => self.expr_to(init, r)?,
                Some(loc) => {
                    let m = self.mark();
                    let t = self.alloc(1, d.span)?;
                    self.expr_to(init, t)?;
                    self.store_var(loc, t)?;
                    self.release(m);
                }
                None => unreachable!("hoisted"),
            }
        }
        Ok(())
    }
}
