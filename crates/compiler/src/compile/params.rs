//! Parameter lists. A plain one (names only) is declared as it always was: parameter i in
//! register i + 1, a captured one moved into a cell (`box_params`). A list with a default, a
//! pattern or a rest parameter keeps one register per position too, in that order; then:
//!
//! - a position that is a pattern (with or without a default) gets a hidden name for its
//!   register, and its pattern's names are declared after every positional register, as more
//!   locals (`declare_pattern`);
//! - every name starts in its dead zone and becomes ready in order: a default (`if (p ===
//!   undefined) p = d`, evaluated at the call, left to right) sees the parameters before it and
//!   throws on the ones after (`function f(a = b, b)`, as JS does); the body's declarations are
//!   not declared yet, so a default cannot see them either;
//! - a rest parameter's register receives an array of the arguments from its position on: the
//!   call puts it there (`Proto::rest`, `tsundere_core::interp::spread`).
//!
//! `length` is the number of parameters before the first default or the rest.
//!
//! A typed function (one with typed parameters or result) trusts its caller to pass exactly its
//! parameters, so its list is plain; a parameter with a default, a pattern or a rest is never
//! `f64` / `i32`.
//!
//! `arguments`: a function whose own code (or an arrow in it) names `arguments` is compiled as
//! if it were written `function f(...arguments) { var [<its parameters>] = arguments; ... }`
//! (`with_arguments`). So `arguments` is a real array of what was passed, not aliased to the
//! parameters (as in strict code, which a module is). Known difference: it is an Array
//! (`Array.isArray(arguments)` is true, it has the array methods), and it has no `callee`.

use swc_common::{Span, Spanned};
use swc_ecma_ast::*;

use super::patterns::Mode;
use super::scope::{Kind, Resolved};
use super::typed::{Sig, Ty, ann_ty};

use super::{Body, Compiler, FnKind, R};
use swc_ecma_visit::{Visit, VisitWith};

/// The message for `arguments` where no function has one (the module's top level, an arrow
/// there).
pub(super) const NO_ARGUMENTS: &str = "`arguments` outside a function";

/// Finds `arguments` in a function's own code and its arrows (not in a nested function or class).
struct ArgumentsUse(bool);

impl Visit for ArgumentsUse {
    fn visit_ident(&mut self, n: &Ident) {
        self.0 |= &*n.sym == "arguments";
    }
    fn visit_function(&mut self, _: &Function) {}
    fn visit_class(&mut self, _: &Class) {}
}

/// For a function (not an arrow) that names `arguments`: the parameter list `...arguments`, the
/// body with `var [<params>] = arguments;` in front, and the function's own `length`. `None`
/// for any other function, and for one that declares a parameter of that name.
pub(super) fn with_arguments(kind: FnKind, params: &[Pat], body: &Body, span: Span) -> Option<(Vec<Pat>, Vec<Stmt>, usize)> {
    let Body::Block(stmts) = body else { return None };
    if matches!(kind, FnKind::Arrow | FnKind::Main) {
        return None;
    }
    let mut declared = ArgumentsUse(false);
    params.iter().for_each(|p| p.visit_with(&mut declared));
    let mut used = ArgumentsUse(false);
    stmts.visit_with(&mut used);
    if declared.0 || !used.0 {
        return None;
    }
    let length = params.iter().position(|p| matches!(p, Pat::Assign(_) | Pat::Rest(_))).unwrap_or(params.len());
    let arguments = || Ident { span, ctxt: Default::default(), sym: "arguments".into(), optional: false };
    let rest = Pat::Rest(RestPat { span, dot3_token: span, arg: Box::new(Pat::Ident(arguments().into())), type_ann: None });
    let mut body = Vec::with_capacity(stmts.len() + 1);
    if !params.is_empty() {
        let list = ArrayPat { span, elems: params.iter().cloned().map(Some).collect(), optional: false, type_ann: None };
        let d = VarDeclarator { span, name: Pat::Array(list), init: Some(Box::new(Expr::Ident(arguments()))), definite: false };
        body.push(Stmt::Decl(Decl::Var(Box::new(VarDecl { span, ctxt: Default::default(), kind: VarDeclKind::Var, declare: false, decls: vec![d] }))));
    }
    body.extend(stmts.iter().cloned());
    Some((vec![rest], body, length))
}

impl Compiler {
    /// Declares the parameters of the function being compiled and runs their defaults and
    /// patterns. `sig`: the declared types of a typed function.
    pub(super) fn params(&mut self, params: &[Pat], sig: Option<&Sig>, span: Span) -> R<()> {
        if params.iter().all(|p| matches!(p, Pat::Ident(_))) {
            for (i, p) in params.iter().enumerate() {
                let Pat::Ident(id) = p else { unreachable!() };
                let (ty, from) = sig.map_or((Ty::Dyn, None), |s| (s.params[i], s.param_keys[i]));
                self.declare_param(id.id.sym.as_str(), ty, from, id.span())?;
                let pred = self.binding_pred(&id.id, None, None, false);
                self.set_pred(id.id.sym.as_str(), pred);
            }
            // A function called as a value converts its typed parameters at its entry, before a
            // closure's cell takes one (`objects::gated`); a constructor after taking its new
            // target (`class::ctor_entry`).
            if self.f().gated {
                if self.f().kind == super::FnKind::Ctor {
                    self.ctor_entry(span)?;
                }
                let typed: Vec<(usize, Ty)> = self.f().scopes[0].iter().filter(|l| l.kind == Kind::Param && l.ty != Ty::Dyn).map(|l| (l.b, l.ty)).filter_map(|(b, t)| match b {
                    super::scope::Binding::Reg(r) | super::scope::Binding::Cell(r) => Some((r, t)),
                    _ => None,
                }).collect();
                for (r, t) in typed {
                    let o = if t == Ty::F64 { tsundere_core::opcode::Op::ToF64 } else { tsundere_core::opcode::Op::ToI32 };
                    self.emit(tsundere_core::opcode::enc_abc(o, r as u32, r as u32, 0));
                }
            }
            self.f().length = params.len();
            self.box_params(span)?;
            return self.fn_prologue(span);
        }
        if let Some(sig) = sig.filter(|s| s.typed()) {
            // Compiled untyped when the compile goes on (`table`).
            let msg = "a function with typed parameters or result takes plain parameters only (no defaults, patterns or rest)";
            self.type_note(span, msg, sig.keys())?;
        }
        for p in params {
            self.untyped_param(p)?;
        }
        let rest = matches!(params.last(), Some(Pat::Rest(_)));
        let length = params.iter().position(|p| matches!(p, Pat::Assign(_) | Pat::Rest(_))).unwrap_or(params.len());
        // One register per position, in order.
        for (i, p) in params.iter().enumerate() {
            match name_of(p) {
                Some(id) => {
                    self.declare_param(id.sym.as_str(), Ty::Dyn, None, id.span)?;
                    let pred = self.binding_pred(id, None, None, false);
                    self.set_pred(id.sym.as_str(), pred);
                }
                None => self.declare_param(&format!("#param{i}"), Ty::Dyn, None, p.span())?,
            }
        }
        self.box_params(span)?;
        self.fn_prologue(span)?;
        let mut names = Vec::new();
        for p in params {
            if let Some(pat) = pattern_of(p) {
                self.declare_pattern(pat, Kind::Param)?;
            }
            if let Some(id) = name_of(p) {
                names.push(id.sym.to_string());
            }
        }
        for n in &names {
            let l = self.f().scopes[0].iter_mut().rev().find(|l| l.name == *n).unwrap();
            l.ready = false;
        }
        for (i, p) in params.iter().enumerate() {
            let reg = i + 1;
            match p {
                Pat::Ident(id) => self.set_ready(id.id.sym.as_str()),
                Pat::Assign(a) => match &*a.left {
                    Pat::Ident(id) => {
                        self.param_default(id.id.sym.as_str(), &a.right, a.span)?;
                        self.set_ready(id.id.sym.as_str());
                    }
                    pat => {
                        let skip = self.jump_unless_undefined(reg, a.span)?;
                        self.expr_to(&a.right, reg)?;
                        let here = self.here();
                        self.patch(skip, here)?;
                        self.pattern(pat, reg, Mode::Declare)?;
                    }
                },
                Pat::Rest(r) => match &*r.arg {
                    Pat::Ident(id) => self.set_ready(id.id.sym.as_str()),
                    pat => self.pattern(pat, reg, Mode::Declare)?,
                },
                pat => self.pattern(pat, reg, Mode::Declare)?,
            }
        }
        let f = self.f();
        f.length = length;
        f.rest = rest;
        Ok(())
    }

    /// Whether the function's parameters are names only (`params` has declared them). A list with
    /// a pattern has a hidden `#param` name, one with a default or a rest a shorter `length`.
    pub(super) fn plain_params(&self) -> bool {
        let f = self.fns.last().unwrap();
        !f.rest && f.length == f.nparams && !f.scopes[0].iter().any(|l| l.name.starts_with("#param"))
    }

    /// `if (name === undefined) name = d` on a parameter, which may be in a cell.
    fn param_default(&mut self, name: &str, d: &Expr, span: Span) -> R<()> {
        let m = self.mark();
        match self.resolve(name) {
            Some(Resolved::Reg(r)) => {
                let skip = self.jump_unless_undefined(r, span)?;
                self.expr_to_named(d, r, name)?;
                let here = self.here();
                self.patch(skip, here)?;
            }
            Some(loc) => {
                let t = self.alloc(1, span)?;
                self.load_var(t, loc)?;
                let skip = self.jump_unless_undefined(t, span)?;
                self.expr_to_named(d, t, name)?;
                self.store_var(loc, t)?;
                let here = self.here();
                self.patch(skip, here)?;
            }
            None => unreachable!("declared"),
        }
        self.release(m);
        Ok(())
    }

    /// A parameter with a default, a pattern or a rest cannot be typed.
    fn untyped_param(&mut self, p: &Pat) -> R<()> {
        let mut ident_ty = |p: &Pat| match p {
            Pat::Ident(id) => self.binding_ty(id),
            _ => (Ty::Dyn, None),
        };
        let (typed, from) = match p {
            Pat::Assign(a) => {
                let (t, from) = ident_ty(&a.left);
                (t != Ty::Dyn, from)
            }
            Pat::Rest(r) => {
                let (t, from) = ident_ty(&r.arg);
                (ann_ty(r.type_ann.as_deref()) != Ty::Dyn || t != Ty::Dyn, from)
            }
            _ => (false, None),
        };
        if typed {
            // Declared untyped when the compile goes on (`table`).
            self.type_note(p.span(), "a parameter with a default value or a rest parameter cannot be f64 / i32", from.into_iter().collect())?;
        }
        if let Some(pat) = pattern_of(p) {
            self.untyped_pattern(pat)?;
        }
        Ok(())
    }
}

/// The name of a parameter that is a name (with or without a default, or a rest).
fn name_of(p: &Pat) -> Option<&Ident> {
    match p {
        Pat::Ident(id) => Some(&id.id),
        Pat::Assign(a) => match &*a.left {
            Pat::Ident(id) => Some(&id.id),
            _ => None,
        },
        Pat::Rest(r) => match &*r.arg {
            Pat::Ident(id) => Some(&id.id),
            _ => None,
        },
        _ => None,
    }
}

/// The pattern of a parameter that is one (with or without a default, or a rest).
fn pattern_of(p: &Pat) -> Option<&Pat> {
    let inner = match p {
        Pat::Assign(a) => &*a.left,
        Pat::Rest(r) => &*r.arg,
        p => p,
    };
    matches!(inner, Pat::Array(_) | Pat::Object(_)).then_some(inner)
}
