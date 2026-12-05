//! TypeScript's `enum` (and `const enum`, compiled the same way), lowered to the statements
//! TypeScript emits for it before anything else is compiled (`lower`): a `var` of the enum's name
//! holding an object, one assignment per member.
//!
//! ```text
//! enum E { A, B = 5, C, D = "d", F = B * 2, G = f() }
//!
//! var E = E || {};                 // a second `enum E` adds to the same object
//! E[E["A"] = 0] = "A";             // a number member: its name to its value and back
//! E[E["B"] = 5] = "B";
//! E[E["C"] = 6] = "C";             // no initialiser: the member before it, plus one
//! E["D"] = "d";                    // a string member: no reverse mapping
//! E[E["F"] = 10] = "F";            // a constant expression, folded
//! E[E["G"] = f()] = "G";           // a computed one: evaluated where the enum is
//! ```
//!
//! - **Constant expressions** are folded as TypeScript folds them: number and string literals, a
//!   template with no substitution, a member declared before (`B`, `E.B`, `E["B"]`), `+ - ~` of a
//!   number, the arithmetic, bitwise and shift operators of numbers, `+` of two strings, in
//!   parentheses. A folded number is what JS computes (`1 << 31` is -2147483648).
//! - **A computed initialiser** runs where the enum is declared, its bare names of the enum's
//!   members read as `E.name` (TypeScript's rewriting); it gets a reverse mapping, as TypeScript
//!   assumes a number.
//! - **Errors**, as TypeScript's: a member with no initialiser after a string member or a
//!   computed one.
//!
//! What differs from `tsc`'s output: nothing a program sees, except that the enum is a `var` of the
//! function (or the module) and not of its block, as `tsc` emits it too. A `const enum` is not
//! inlined at its uses: it is an object like any enum (TypeScript's `preserveConstEnums`).
//! `declare enum` is erased (`stmt::erased`).

use swc_common::Span;
use swc_ecma_ast::*;
use swc_ecma_visit::{VisitMut, VisitMutWith};

/// A member's value when it is a constant.
#[derive(Clone)]
enum Const {
    Num(f64),
    Str(String),
}

/// The module with its enums lowered (see the module comment), or `None` when it has none; `Err`
/// with the place and the reason for an enum TypeScript refuses.
pub(super) fn lower(module: &Module) -> Result<Option<Module>, (Span, String)> {
    let mut find = Finder(false);
    swc_ecma_visit::VisitWith::visit_with(module, &mut find);
    if !find.0 {
        return Ok(None);
    }
    let mut m = module.clone();
    let mut l = Lowering { err: None };
    m.visit_mut_with(&mut l);
    match l.err {
        Some(e) => Err(e),
        None => Ok(Some(m)),
    }
}

/// Whether the module declares an enum that is not erased.
struct Finder(bool);

impl swc_ecma_visit::Visit for Finder {
    fn visit_ts_enum_decl(&mut self, e: &TsEnumDecl) {
        self.0 |= !e.declare;
    }
}

struct Lowering {
    err: Option<(Span, String)>,
}

impl VisitMut for Lowering {
    fn visit_mut_stmts(&mut self, stmts: &mut Vec<Stmt>) {
        stmts.visit_mut_children_with(self);
        if !stmts.iter().any(|s| matches!(s, Stmt::Decl(Decl::TsEnum(e)) if !e.declare)) {
            return;
        }
        let old = core::mem::take(stmts);
        for s in old {
            match s {
                Stmt::Decl(Decl::TsEnum(e)) if !e.declare => match statements(&e) {
                    Ok(lowered) => stmts.extend(lowered),
                    Err(e) => {
                        self.err.get_or_insert(e);
                    }
                },
                s => stmts.push(s),
            }
        }
    }

    fn visit_mut_module_items(&mut self, items: &mut Vec<ModuleItem>) {
        items.visit_mut_children_with(self);
        if !items.iter().any(|s| matches!(s, ModuleItem::Stmt(Stmt::Decl(Decl::TsEnum(e))) if !e.declare)) {
            return;
        }
        let old = core::mem::take(items);
        for s in old {
            match s {
                ModuleItem::Stmt(Stmt::Decl(Decl::TsEnum(e))) if !e.declare => match statements(&e) {
                    Ok(lowered) => items.extend(lowered.into_iter().map(ModuleItem::Stmt)),
                    Err(e) => {
                        self.err.get_or_insert(e);
                    }
                },
                s => items.push(s),
            }
        }
    }
}

fn ident(id: &Ident) -> Expr {
    Expr::Ident(id.clone())
}

fn str_lit(text: &str, span: Span) -> Expr {
    Expr::Lit(Lit::Str(Str { span, value: text.into(), raw: None }))
}

fn num_lit(value: f64, span: Span) -> Expr {
    Expr::Lit(Lit::Num(Number { span, value, raw: None }))
}

/// `obj[key]`.
fn index(obj: Expr, key: Expr, span: Span) -> MemberExpr {
    MemberExpr { span, obj: Box::new(obj), prop: MemberProp::Computed(ComputedPropName { span, expr: Box::new(key) }) }
}

/// `target = value`.
fn assign(target: MemberExpr, value: Expr, span: Span) -> Expr {
    Expr::Assign(AssignExpr { span, op: AssignOp::Assign, left: AssignTarget::Simple(SimpleAssignTarget::Member(target)), right: Box::new(value) })
}

fn expr_stmt(e: Expr, span: Span) -> Stmt {
    Stmt::Expr(ExprStmt { span, expr: Box::new(e) })
}

/// A member's name as JS text.
fn member_name(id: &TsEnumMemberId) -> Result<String, (Span, String)> {
    match id {
        TsEnumMemberId::Ident(i) => Ok(i.sym.to_string()),
        TsEnumMemberId::Str(s) => s.value.as_str().map(str::to_string).ok_or_else(|| (s.span, "an enum member's name is not valid text".to_string())),
    }
}

/// The statements of one enum declaration (see the module comment).
fn statements(e: &TsEnumDecl) -> Result<Vec<Stmt>, (Span, String)> {
    let span = e.span;
    let name = &e.id;
    // `var E = E || {};`
    let init = Expr::Bin(BinExpr { span, op: BinaryOp::LogicalOr, left: Box::new(ident(name)), right: Box::new(Expr::Object(ObjectLit { span, props: Vec::new() })) });
    let decl = VarDeclarator { span, name: Pat::Ident(BindingIdent { id: name.clone(), type_ann: None }), init: Some(Box::new(init)), definite: false };
    let mut out = vec![Stmt::Decl(Decl::Var(Box::new(VarDecl { span, ctxt: Default::default(), kind: VarDeclKind::Var, declare: false, decls: vec![decl] })))];
    let names: Vec<String> = e.members.iter().map(|m| member_name(&m.id)).collect::<Result<_, _>>()?;
    // The constant value of each member so far (`None`: computed), by name.
    let mut known: Vec<(String, Option<Const>)> = Vec::new();
    // What a member with no initialiser takes: the one before plus one (the first: 0).
    let mut next: Result<f64, &'static str> = Ok(0.0);
    for (m, key) in e.members.iter().zip(&names) {
        let span = m.span;
        let value = match &m.init {
            None => match next {
                Ok(n) => Some(Const::Num(n)),
                Err(why) => return Err((span, format!("enum member `{key}` needs an initializer: {why}"))),
            },
            Some(init) => fold(init, name, &known),
        };
        let target = || index(ident(name), str_lit(key, span), span);
        let stmt = match &value {
            Some(Const::Str(s)) => assign(target(), str_lit(s, span), span),
            Some(Const::Num(n)) => {
                // `E[E["k"] = n] = "k"`
                let inner = assign(target(), num_lit(*n, span), span);
                assign(index(ident(name), inner, span), str_lit(key, span), span)
            }
            None => {
                let mut init = m.init.clone().unwrap();
                init.visit_mut_with(&mut Qualify { enum_name: name, members: &names });
                let inner = assign(target(), *init, span);
                assign(index(ident(name), inner, span), str_lit(key, span), span)
            }
        };
        out.push(expr_stmt(stmt, span));
        next = match &value {
            Some(Const::Num(n)) => Ok(n + 1.0),
            Some(Const::Str(_)) => Err("the member before it is a string"),
            None => Err("the member before it is computed"),
        };
        known.push((key.clone(), value));
    }
    Ok(out)
}

/// A computed initialiser's bare names of the enum's members, read as `E.name` (TypeScript's
/// rewriting). A function inside that declares the name itself is not looked into.
struct Qualify<'a> {
    enum_name: &'a Ident,
    members: &'a [String],
}

impl VisitMut for Qualify<'_> {
    fn visit_mut_expr(&mut self, e: &mut Expr) {
        if let Expr::Ident(id) = e
            && self.members.iter().any(|m| id.sym == *m.as_str())
        {
            let span = id.span;
            *e = Expr::Member(index(ident(self.enum_name), str_lit(id.sym.as_ref(), span), span));
            return;
        }
        e.visit_mut_children_with(self);
    }

    fn visit_mut_function(&mut self, _: &mut Function) {}
    fn visit_mut_arrow_expr(&mut self, _: &mut ArrowExpr) {}
    fn visit_mut_class(&mut self, _: &mut Class) {}
}

/// The constant value of an initialiser, when it is a constant expression (see the module
/// comment): `known` holds the members before it.
fn fold(e: &Expr, enum_name: &Ident, known: &[(String, Option<Const>)]) -> Option<Const> {
    let member = |name: &str| known.iter().rev().find(|(k, _)| k == name).and_then(|(_, v)| v.clone());
    match e {
        Expr::Lit(Lit::Num(n)) => Some(Const::Num(n.value)),
        Expr::Lit(Lit::Str(s)) => s.value.as_str().map(|s| Const::Str(s.to_string())),
        Expr::Tpl(t) if t.exprs.is_empty() && t.quasis.len() == 1 => t.quasis[0].cooked.as_ref().and_then(|c| c.as_str()).map(|s| Const::Str(s.to_string())),
        Expr::Paren(p) => fold(&p.expr, enum_name, known),
        Expr::Ident(id) => member(id.sym.as_ref()),
        Expr::Member(m) if matches!(&*m.obj, Expr::Ident(o) if o.sym == enum_name.sym) => match &m.prop {
            MemberProp::Ident(p) => member(p.sym.as_ref()),
            MemberProp::Computed(c) => match &*c.expr {
                Expr::Lit(Lit::Str(s)) => s.value.as_str().and_then(member),
                _ => None,
            },
            _ => None,
        },
        Expr::Unary(u) => match (u.op, fold(&u.arg, enum_name, known)?) {
            (UnaryOp::Plus, Const::Num(n)) => Some(Const::Num(n)),
            (UnaryOp::Minus, Const::Num(n)) => Some(Const::Num(-n)),
            (UnaryOp::Tilde, Const::Num(n)) => Some(Const::Num(!to_int32(n) as f64)),
            _ => None,
        },
        Expr::Bin(b) => {
            let (l, r) = (fold(&b.left, enum_name, known)?, fold(&b.right, enum_name, known)?);
            match (l, r) {
                (Const::Str(l), Const::Str(r)) if b.op == BinaryOp::Add => Some(Const::Str(l + &r)),
                (Const::Num(l), Const::Num(r)) => binary(b.op, l, r).map(Const::Num),
                _ => None,
            }
        }
        _ => None,
    }
}

/// ToInt32.
fn to_int32(n: f64) -> i32 {
    tsundere_core::number::to_int32(n)
}

/// `l op r` of numbers, as JS computes it.
fn binary(op: BinaryOp, l: f64, r: f64) -> Option<f64> {
    let shift = (to_int32(r) as u32) & 31;
    Some(match op {
        BinaryOp::Add => l + r,
        BinaryOp::Sub => l - r,
        BinaryOp::Mul => l * r,
        BinaryOp::Div => l / r,
        BinaryOp::Mod => l % r,
        BinaryOp::Exp => tsundere_core::number::exponentiate(l, r),
        BinaryOp::BitAnd => (to_int32(l) & to_int32(r)) as f64,
        BinaryOp::BitOr => (to_int32(l) | to_int32(r)) as f64,
        BinaryOp::BitXor => (to_int32(l) ^ to_int32(r)) as f64,
        BinaryOp::LShift => to_int32(l).wrapping_shl(shift) as f64,
        BinaryOp::RShift => (to_int32(l) >> shift) as f64,
        BinaryOp::ZeroFillRShift => ((to_int32(l) as u32) >> shift) as f64,
        _ => return None,
    })
}
