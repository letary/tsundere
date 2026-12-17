//! Expressions into registers: names, literals, operators, function, object and array literals,
//! member reads and calls. Conditions and comparisons are in `cond`, assignments and updates in
//! `assign`, operators on typed operands in `typed`.
//!
//! Rules that keep the generated code correct (every code generator keeps them, not only this
//! module's):
//!
//! - `expr_to(e, dst)` writes `dst` only as its last instruction, so `x = f(x)` and `x = x + 1`
//!   need no copy. Forms that must write early (`&&`, `||`, `?:`) go through a temporary when
//!   `dst` is a named local.
//! - A sub-expression never uses the parent's `dst` as scratch.
//! - A call window is allocated at the top of the temporaries: everything above it is dead, which
//!   is what the frame protocol in `interp.rs` relies on. A call window is
//!   `callee, link, link, this, args...`.
//! - A local read before something evaluated later is copied first when that later part assigns
//!   to it: a left operand (`operand`), the object of a member (`stable`).
//! - A local is read only after its declaration has run (`scope`, "The temporal dead zone"):
//!   every read of a name goes through `expr_to` / `expr_any` / `operand` / `stable`, which
//!   compile a read in the dead zone to a throw.
//!
//! A new expression kind is handled in these places; the ones marked "safe" do something
//! conservative with a kind they do not know, the others must be extended before the kind is
//! accepted:
//!
//! - `expr_to` (and `discard`, `cond` for the forms they compile themselves): the code. Safe: an
//!   unknown kind is "expression is not supported yet".
//! - `typed::ety`, its static type. Safe: unknown is dynamic, which no typed place accepts
//!   without a gate.
//! - `assigns_to` here, whether it can assign a local. Safe: unknown is "yes".
//! - `strings::inert`, whether it can run code that changes an earlier read. Safe: unknown is
//!   "no".
//! - `counter::Writes`, the writes the loop-counter proof sees. Safe for a new assignment target
//!   form (it writes every name), not for a new node that assigns a binding without being an
//!   `AssignExpr` / `UpdateExpr`: that node must be added there, or an `i32` counter step can
//!   overflow unchecked.
//! - `unparen`, for a new wrapper that only carries types (`TsInstantiation`, ...). Safe: an
//!   unknown wrapper is not supported.

use tsundere_core::Value;
use tsundere_core::build::intern;
use tsundere_core::opcode::{Op, enc_abc, enc_abx};
use swc_common::{Span, Spanned};
use swc_ecma_ast::*;

use super::operators::assigns_to_more;
use super::params::NO_ARGUMENTS;
use super::scope::Resolved;
use super::structs::LiteralPlace;
use super::spread::has_spread;
use super::strings::literal_key;
use super::structs::Pred;
use super::typed::{ETy, Ty};
use super::{Compiler, Patch, R};

pub(super) fn unparen(mut e: &Expr) -> &Expr {
    loop {
        e = match e {
            Expr::Paren(p) => &p.expr,
            Expr::TsAs(t) => &t.expr,
            Expr::TsNonNull(t) => &t.expr,
            Expr::TsTypeAssertion(t) => &t.expr,
            Expr::TsConstAssertion(t) => &t.expr,
            Expr::TsSatisfies(t) => &t.expr,
            _ => return e,
        }
    }
}

/// The fewest elements of an array literal of constants that is made from a template
/// (`NewArrK`). Measured (x64, a literal made 2 million times in a loop): a template makes one of
/// 2 elements in 31 ns against 32 element by element, of 4 in 31 against 34, of 32 in 43 against
/// 74; of one in the same time, so a literal of one element stays as it is.
const TEMPLATE_MIN: usize = 2;

/// The numbers of the realm's `Math` (ECMAScript's value properties of it: read-only, never
/// configurable).
const MATH_NUMBERS: &[(&str, f64)] = &[
    ("E", core::f64::consts::E),
    ("LN10", core::f64::consts::LN_10),
    ("LN2", core::f64::consts::LN_2),
    ("LOG10E", core::f64::consts::LOG10_E),
    ("LOG2E", core::f64::consts::LOG2_E),
    ("PI", core::f64::consts::PI),
    ("SQRT1_2", core::f64::consts::FRAC_1_SQRT_2),
    ("SQRT2", core::f64::consts::SQRT_2),
];

/// Whether anything in the module binds or assigns a `Math` (a declaration, a parameter, an
/// assignment's or a pattern's target, `Math++`), at any depth: where nothing does, the module's
/// `Math` holds the realm's object from its first instruction to its last.
pub(super) fn binds_math(module: &Module) -> bool {
    use swc_ecma_visit::{Visit, VisitWith};
    struct Binds(bool);
    impl Visit for Binds {
        fn visit_binding_ident(&mut self, b: &BindingIdent) {
            self.0 |= b.id.sym == "Math";
        }
        fn visit_update_expr(&mut self, u: &UpdateExpr) {
            self.0 |= matches!(unparen(&u.arg), Expr::Ident(id) if id.sym == "Math");
            u.visit_children_with(self);
        }
        fn visit_fn_decl(&mut self, f: &FnDecl) {
            self.0 |= f.ident.sym == "Math";
            f.visit_children_with(self);
        }
        fn visit_class_decl(&mut self, c: &ClassDecl) {
            self.0 |= c.ident.sym == "Math";
            c.visit_children_with(self);
        }
    }
    let mut b = Binds(false);
    module.visit_with(&mut b);
    b.0
}

pub(super) fn const_num(e: &Expr) -> Option<f64> {
    match unparen(e) {
        Expr::Lit(Lit::Num(n)) => Some(n.value),
        Expr::Unary(u) if u.op == UnaryOp::Minus => const_num(&u.arg).map(|v| -v),
        Expr::Unary(u) if u.op == UnaryOp::Plus => const_num(&u.arg),
        _ => None,
    }
}

/// Whether `e` is a boolean that `cond` decides with jumps of its own: a comparison, `!`, and
/// `&&` / `||` of them.
fn bool_valued(e: &Expr) -> bool {
    match unparen(e) {
        Expr::Unary(u) => u.op == UnaryOp::Bang,
        Expr::Bin(b) => match b.op {
            BinaryOp::Lt
            | BinaryOp::LtEq
            | BinaryOp::Gt
            | BinaryOp::GtEq
            | BinaryOp::EqEqEq
            | BinaryOp::NotEqEq
            | BinaryOp::EqEq
            | BinaryOp::NotEq => true,
            BinaryOp::LogicalAnd | BinaryOp::LogicalOr => bool_valued(&b.left) && bool_valued(&b.right),
            _ => false,
        },
        _ => false,
    }
}

/// Whether evaluating `e` can assign the local `name`. Unknown forms count as "yes".
pub(super) fn assigns_to(e: &Expr, name: &str) -> bool {
    match unparen(e) {
        Expr::Lit(_) | Expr::Ident(_) | Expr::Arrow(_) | Expr::Fn(_) | Expr::This(_) | Expr::PrivateName(_) => false,
        Expr::Bin(b) => assigns_to(&b.left, name) || assigns_to(&b.right, name),
        Expr::Unary(u) => assigns_to(&u.arg, name),
        Expr::Tpl(t) => t.exprs.iter().any(|e| assigns_to(e, name)),
        Expr::Cond(c) => assigns_to(&c.test, name) || assigns_to(&c.cons, name) || assigns_to(&c.alt, name),
        Expr::Update(u) => match unparen(&u.arg) {
            Expr::Ident(id) => id.sym.as_str() == name,
            other => assigns_to(other, name),
        },
        Expr::Assign(a) => {
            let target = match &a.left {
                AssignTarget::Simple(SimpleAssignTarget::Ident(id)) => id.id.sym.as_str() == name,
                AssignTarget::Simple(SimpleAssignTarget::Member(m)) => member_assigns(m, name),
                _ => true,
            };
            target || assigns_to(&a.right, name)
        }
        Expr::Call(c) => {
            let callee = match &c.callee {
                Callee::Expr(e) => assigns_to(e, name),
                _ => true,
            };
            callee || c.args.iter().any(|a| assigns_to(&a.expr, name))
        }
        Expr::Member(m) => member_assigns(m, name),
        Expr::Array(a) => a.elems.iter().flatten().any(|el| assigns_to(&el.expr, name)),
        inner @ (Expr::Seq(_) | Expr::OptChain(_)) => assigns_to_more(inner, name).unwrap(),
        Expr::Object(o) => o.props.iter().any(|p| match p {
            PropOrSpread::Prop(p) => match &**p {
                Prop::KeyValue(kv) => assigns_to(&kv.value, name),
                Prop::Shorthand(_) => false,
                _ => true,
            },
            PropOrSpread::Spread(_) => true,
        }),
        _ => true,
    }
}

fn member_assigns(m: &MemberExpr, name: &str) -> bool {
    assigns_to(&m.obj, name)
        || match &m.prop {
            MemberProp::Computed(c) => assigns_to(&c.expr, name),
            _ => false,
        }
}

impl Compiler {
    /// Evaluates for effect only. The operators that choose what runs (`a && b()`, `a || b()`,
    /// `a ?? b()`, `a ? b() : c()`, `a?.b()`, a comma's parts: a minifier's statements) are
    /// control flow here, with no value made, and each part they run is a statement's (its
    /// position); `!` and `void` evaluate their operand; a constant is nothing.
    pub(super) fn discard(&mut self, e: &Expr) -> R<()> {
        // A value dropped is no part of a converting tree (`convert`).
        if self.conv_view {
            self.conv_view = false;
            let r = self.discard(e);
            self.conv_view = true;
            return r;
        }
        match unparen(e) {
            Expr::Update(u) => self.update(u, None),
            Expr::Assign(a) => self.assign(a, None),
            Expr::Call(c) => self.call(c, None),
            Expr::Bin(b) if matches!(b.op, BinaryOp::LogicalAnd | BinaryOp::LogicalOr | BinaryOp::NullishCoalescing) && self.const_truthy(&b.right).is_some() => {
                self.discard(&b.left)
            }
            Expr::Bin(b) if matches!(b.op, BinaryOp::LogicalAnd | BinaryOp::LogicalOr) => {
                let skip = self.cond(&b.left, b.op == BinaryOp::LogicalOr)?;
                self.position(b.right.span().lo);
                self.discard(&b.right)?;
                let here = self.here();
                self.patch_all(skip, here)
            }
            Expr::Bin(b) if b.op == BinaryOp::NullishCoalescing => {
                let m = self.mark();
                let l = self.expr_any(&b.left)?;
                let pos = self.emit(enc_abc(Op::JmpNotNil, l as u32, 0, 0));
                self.emit(0);
                self.release(m);
                self.position(b.right.span().lo);
                self.discard(&b.right)?;
                let here = self.here();
                self.patch(Patch::Aux(pos), here)
            }
            Expr::Cond(c) => {
                // A branch that is a constant does nothing: `a ? b() : 0` is `a && b()`.
                let (cons, alt) = (self.const_truthy(&c.cons).is_none(), self.const_truthy(&c.alt).is_none());
                let jf = self.cond(&c.test, !cons)?;
                if cons {
                    self.position(c.cons.span().lo);
                    self.discard(&c.cons)?;
                }
                if cons && alt {
                    let j = self.jmp();
                    let here = self.here();
                    self.patch_all(jf, here)?;
                    self.position(c.alt.span().lo);
                    self.discard(&c.alt)?;
                    let here = self.here();
                    self.patch(j, here)
                } else {
                    if alt {
                        self.position(c.alt.span().lo);
                        self.discard(&c.alt)?;
                    }
                    let here = self.here();
                    self.patch_all(jf, here)
                }
            }
            Expr::Seq(s) => s.exprs.iter().try_for_each(|e| {
                self.position(e.span().lo);
                self.discard(e)
            }),
            Expr::OptChain(o) => self.opt_chain_discard(o),
            // ToBoolean runs no code.
            Expr::Unary(u) if matches!(u.op, UnaryOp::Bang | UnaryOp::Void) => self.discard(&u.arg),
            e if self.const_truthy(e).is_some() => Ok(()),
            other => {
                let m = self.mark();
                let t = self.alloc(1, other.span())?;
                self.expr_to(other, t)?;
                self.release(m);
                Ok(())
            }
        }
    }

    /// The register that holds the value: the local itself for a local (and `this`), a fresh
    /// temporary otherwise (the caller releases it with its mark).
    pub(super) fn expr_any(&mut self, e: &Expr) -> R<usize> {
        let r = self.expr_any_in(e)?;
        // What the value was declared, for the instructions that read it (`emit`).
        let hint = self.declared_kind(e);
        self.f().reg_hint[r] = hint;
        Ok(r)
    }

    /// What `e` was declared to hold (`Proto::hints`' codes): a typed array by its element type
    /// (1 to 9, `TypedArray`'s order), a dense array of doubles (10) or int32s (11), an array of
    /// any other elements (12), a string (13); 0 for anything else. A string literal, a template
    /// and a sum with a string operand are strings whatever is declared.
    pub(super) fn declared_kind(&self, e: &Expr) -> u8 {
        match unparen(e) {
            Expr::Lit(Lit::Str(_)) | Expr::Tpl(_) => return 13,
            s @ Expr::Bin(b) if b.op == BinaryOp::Add => return if self.string_sum(s, &mut 32) { 13 } else { 0 },
            Expr::Ident(_) | Expr::Member(_) | Expr::This(_) => {}
            _ => return 0,
        }
        match self.pred_of(e) {
            Pred::Typed(t) => 1 + t as u8,
            Pred::Dense(Ty::F64, _) => 10,
            Pred::Dense(Ty::I32, _) => 11,
            Pred::ObjElems(_) | Pred::Array => 12,
            Pred::Str => 13,
            _ => 0,
        }
    }

    /// Whether the sum `e` has an operand that is a string (`declared_kind`), looked for in its
    /// first `budget` nodes, the right operand first: each sum of a chain asks for its own, so a
    /// long chain would ask quadratically often.
    fn string_sum(&self, e: &Expr, budget: &mut u32) -> bool {
        if *budget == 0 {
            return false;
        }
        *budget -= 1;
        match unparen(e) {
            Expr::Bin(b) if b.op == BinaryOp::Add => self.string_sum(&b.right, budget) || self.string_sum(&b.left, budget),
            e => self.declared_kind(e) == 13,
        }
    }

    fn expr_any_in(&mut self, e: &Expr) -> R<usize> {
        let e = unparen(e);
        if let Expr::Ident(id) = e {
            self.check_use(id.sym.as_str(), id.span)?;
            // A variable declared `number` in a converting tree is read converted
            // (`convert::num_read`), into a register of its own.
            if let Some(Resolved::Reg(r)) = self.resolve(id.sym.as_str())
                && !self.in_tdz(id.sym.as_str())
                && !(self.conv_view && self.num_read(e))
            {
                return Ok(r);
            }
        }
        // `this` in its own function's register, once nothing can find it unbound.
        if let Expr::This(_) = e
            && !self.this_may_be_unbound()
            && let Some(Resolved::Reg(r)) = self.resolve("this")
        {
            return Ok(r);
        }
        let t = self.alloc(1, e.span())?;
        self.expr_to(e, t)?;
        Ok(t)
    }

    /// A left operand: copied when the right operand may assign it.
    pub(super) fn operand(&mut self, l: &Expr, r: &Expr) -> R<usize> {
        self.stable(l, &[r])
    }

    /// `e` in a register that keeps its value while `later` is evaluated: a local one of them
    /// assigns is copied to a temporary.
    pub(super) fn stable(&mut self, e: &Expr, later: &[&Expr]) -> R<usize> {
        if let Expr::Ident(id) = unparen(e)
            && let Some(Resolved::Reg(r)) = self.resolve(id.sym.as_str())
            && !self.in_tdz(id.sym.as_str())
            && later.iter().any(|x| assigns_to(x, id.sym.as_str()))
            // (A variable declared `number` in a converting tree is converted into a temporary.)
            && !(self.conv_view && self.num_read(e))
        {
            self.check_use(id.sym.as_str(), id.span)?;
            let t = self.alloc(1, e.span())?;
            self.mov(t, r);
            let hint = self.declared_kind(e);
            self.f().reg_hint[t] = hint;
            return Ok(t);
        }
        self.expr_any(e)
    }

    /// The primitive `e` is, when evaluating it does nothing and its value is known: `true`,
    /// `false`, `null`, `undefined` that no binding shadows, and a minifier's spellings of them
    /// (`!0`, `!1`, `void 0`: `!` and `void` of such an expression or of a number or string
    /// literal).
    pub(super) fn const_prim(&self, e: &Expr) -> Option<Value> {
        match unparen(e) {
            Expr::Lit(Lit::Bool(b)) => Some(Value::bool(b.value)),
            Expr::Lit(Lit::Null(_)) => Some(Value::NULL),
            Expr::Ident(id) if id.sym.as_str() == "undefined" && self.find("undefined").is_none() => Some(Value::UNDEFINED),
            Expr::Unary(u) if u.op == UnaryOp::Void => self.const_truthy(&u.arg).map(|_| Value::UNDEFINED),
            Expr::Unary(u) if u.op == UnaryOp::Bang => self.const_truthy(&u.arg).map(|t| Value::bool(!t)),
            _ => None,
        }
    }

    /// The truthiness of an expression `const_prim` knows, of a number or string literal, or of a
    /// module's constant of a number (`scope::module_const`): evaluating any of them does nothing.
    pub(super) fn const_truthy(&self, e: &Expr) -> Option<bool> {
        match unparen(e) {
            Expr::Lit(Lit::Num(n)) => Some(n.value != 0.0 && !n.value.is_nan()),
            Expr::Lit(Lit::Str(s)) => Some(s.value.to_ill_formed_utf16().next().is_some()),
            e @ Expr::Ident(_) if let Some((n, _)) = self.module_const(e) => Some(n != 0.0 && !n.is_nan()),
            e => self.const_prim(e).map(|v| v == Value::TRUE),
        }
    }

    /// `R[dst] = ` the primitive `v` (`LoadPrim`).
    pub(super) fn load_prim(&mut self, dst: usize, v: Value) {
        let n = (0..4).find(|n| Value::prim(*n) == v).expect("a primitive");
        self.emit(enc_abc(Op::LoadPrim, dst as u32, n, 0));
    }

    pub(super) fn expr_to(&mut self, e: &Expr, dst: usize) -> R<()> {
        let e = unparen(e);
        // A converting tree (`convert`) is its typed operations and its reads: anything else in it
        // (a call's arguments, a comparison, an assignment) is compiled as it always is.
        if self.conv_view && !self.keeps_conv(e) {
            self.conv_view = false;
            let r = self.expr_to(e, dst);
            self.conv_view = true;
            return r;
        }
        // `true`, `null`, `undefined`, `!0`, `void 0`.
        if let Some(v) = self.const_prim(e) {
            self.load_prim(dst, v);
            return Ok(());
        }
        // A typed field (`structs`): in a region's typed code a guarded read; a typed tree of
        // them, a region; in a converting tree, a converting read.
        if self.spec.is_some() {
            if let Some(g) = self.guard_of(e) {
                return self.guard_read(g, dst);
            }
            if let Some(g) = self.elem_of(e) {
                return self.elem_read(g, dst);
            }
            if self.spec_math(e).is_some() {
                return self.spec_math_to(e, dst);
            }
        } else if self.conv_view {
            if self.conv_expr(e, dst)? {
                return Ok(());
            }
        } else if self.num_tree(e) {
            // Arithmetic on numbers by their declarations (`convert::num_tree`: properties
            // declared numbers, typed fields): a converting tree, its value left as
            // a value.
            self.conv_view = true;
            let r = self.expr_to(e, dst);
            self.conv_view = false;
            return r;
        } else if let Some(t) = self.region_ty(e).filter(|_| self.region_worth(e)) {
            return self.region(e, dst, Ty::Dyn, t);
        } else {
            self.note_lone_read(e);
        }
        // Arithmetic of constants, a constant of `Math`: the number (`num_of`).
        if matches!(e, Expr::Bin(_) | Expr::Member(_))
            && let Some(n) = self.num_of(e)
        {
            return self.load_num(dst, n);
        }
        match e {
            Expr::Lit(Lit::Num(n)) => self.load_num(dst, n.value)?,
            Expr::Lit(Lit::Str(st)) => self.string_lit(st, dst)?,
            Expr::Lit(Lit::Regex(re)) => self.regex_lit(re, dst)?,
            Expr::Lit(Lit::BigInt(b)) => self.bigint_lit(b, dst)?,
            Expr::Tpl(t) => self.template(t, dst)?,
            // A module's constant of a number, its declaration run: the value its slot holds.
            Expr::Ident(_) if let Some((n, ty)) = self.module_const(e) => self.load_val(dst, super::scope::slot_value(n, ty))?,
            Expr::Ident(id) => {
                let name = id.sym.as_str();
                self.check_use(name, id.span)?;
                match self.resolve(name) {
                    // Unreachable after the throw; `dst` still gets a value.
                    Some(_) if self.in_tdz(name) => {
                        self.throw_tdz(name, id.span)?;
                        self.emit(enc_abc(Op::LoadPrim, dst as u32, 0, 0));
                    }
                    Some(loc) => self.load_var(dst, loc)?,
                    None if name == "arguments" => return Err(self.err(id.span, NO_ARGUMENTS)),
                    // No binding in the module or the realm: the global object's property when
                    // this runs (a host's global, one a program put on `globalThis`), a
                    // ReferenceError if it has none.
                    None => {
                        self.emit(enc_abc(Op::GetGlobal, dst as u32, 0, 0));
                        self.emit(intern(name));
                    }
                }
            }
            Expr::Bin(b) => match b.op {
                BinaryOp::LogicalAnd | BinaryOp::LogicalOr if bool_valued(&b.left) => {
                    // The left side is a comparison: it decides with its own jumps, and its value
                    // then is false (`&&`) or true (`||`), written first. Writes early: go
                    // through a temporary when `dst` is a variable.
                    let and = b.op == BinaryOp::LogicalAnd;
                    let m = self.mark();
                    let t = if self.is_local_reg(dst) { self.alloc(1, b.span)? } else { dst };
                    self.load_prim(t, Value::bool(!and));
                    let skip = self.cond(&b.left, !and)?;
                    self.expr_to(&b.right, t)?;
                    let here = self.here();
                    self.patch_all(skip, here)?;
                    self.mov(dst, t);
                    self.release(m);
                }
                BinaryOp::LogicalAnd | BinaryOp::LogicalOr => {
                    // Writes early: go through a temporary when `dst` is a variable.
                    let m = self.mark();
                    let t = if self.is_local_reg(dst) { self.alloc(1, b.span)? } else { dst };
                    self.expr_to(&b.left, t)?;
                    let op = if b.op == BinaryOp::LogicalAnd { Op::JmpIfNot } else { Op::JmpIf };
                    let pos = self.emit(enc_abc(op, t as u32, 0, 0));
                    self.emit(0);
                    self.expr_to(&b.right, t)?;
                    let here = self.here();
                    self.patch(Patch::Aux(pos), here)?;
                    self.mov(dst, t);
                    self.release(m);
                }
                BinaryOp::NullishCoalescing => self.nullish(b, dst)?,
                BinaryOp::Lt
                | BinaryOp::LtEq
                | BinaryOp::Gt
                | BinaryOp::GtEq
                | BinaryOp::EqEqEq
                | BinaryOp::NotEqEq
                | BinaryOp::EqEq
                | BinaryOp::NotEq => self.bool_value(e, dst)?,
                BinaryOp::InstanceOf => {
                    let m = self.mark();
                    let l = self.operand(&b.left, &b.right)?;
                    let r = self.expr_any(&b.right)?;
                    self.emit(enc_abc(Op::InstanceOf, dst as u32, l as u32, r as u32));
                    self.release(m);
                }
                BinaryOp::In => self.in_op(b, dst)?,
                _ if !self.index_arith && matches!(self.ety(e), ETy::F64 | ETy::I32) => self.typed_bin(b, dst)?,
                _ => {
                    let m = self.mark();
                    // `k * x` is `x * k` for numbers: use the constant form.
                    let (left, right) = if b.op == BinaryOp::Mul && self.num_value(&b.left).is_some() && self.num_value(&b.right).is_none() {
                        (&b.right, &b.left)
                    } else {
                        (&b.left, &b.right)
                    };
                    let l = self.operand(left, right)?;
                    self.binary(b.op, l, right, dst, b.span)?;
                    self.release(m);
                }
            },
            Expr::Unary(u) => match u.op {
                UnaryOp::Minus => {
                    if let Some(n) = self.num_of(e) {
                        self.load_num(dst, n)?;
                    } else {
                        let m = self.mark();
                        let mut r = self.expr_any(&u.arg)?;
                        // `-x` of an int32 can be -0 or 2^31: an i32 is negated as a double, so
                        // the result is always one (the type is f64).
                        if self.ety(&u.arg) == ETy::I32 {
                            let t = self.alloc(1, u.span)?;
                            self.emit(enc_abc(Op::WToF, t as u32, r as u32, 0));
                            r = t;
                        }
                        self.emit(enc_abc(Op::Neg, dst as u32, r as u32, 0));
                        self.release(m);
                    }
                }
                UnaryOp::Tilde => {
                    let m = self.mark();
                    let mut r = self.expr_any(&u.arg)?;
                    // An f64 is converted as `~` converts it (ToInt32): the result is an i32. (A
                    // dynamic operand is not: `~1n` is a BigInt.)
                    if self.ety(&u.arg) == ETy::F64 {
                        let t = self.alloc(1, u.span)?;
                        self.emit(enc_abc(Op::ToI32, t as u32, r as u32, 0));
                        r = t;
                    }
                    self.emit(enc_abc(Op::BitNot, dst as u32, r as u32, 0));
                    self.release(m);
                }
                UnaryOp::Plus => {
                    if let Some(n) = self.num_of(e) {
                        self.load_num(dst, n)?;
                    } else {
                        let m = self.mark();
                        let r = self.expr_any(&u.arg)?;
                        self.emit(enc_abc(Op::ToNum, dst as u32, r as u32, 0));
                        self.release(m);
                    }
                }
                UnaryOp::TypeOf => self.type_of(&u.arg, dst)?,
                UnaryOp::Bang => self.bool_value(e, dst)?,
                UnaryOp::Delete => self.delete(u, dst)?,
                UnaryOp::Void => self.void(u, dst)?,
            },
            // Typed branches: each converted to the type of the whole (`typed`).
            Expr::Cond(c) if matches!(self.ety(e), ETy::F64 | ETy::I32) => {
                let want = if self.ety(e) == ETy::F64 { Ty::F64 } else { Ty::I32 };
                self.typed_cond(c, dst, want, "a branch of `?:`", &[])?;
            }
            Expr::Cond(c) => {
                let m = self.mark();
                let t = if self.is_local_reg(dst) { self.alloc(1, c.span)? } else { dst };
                let jf = self.cond(&c.test, false)?;
                self.expr_to(&c.cons, t)?;
                let j = self.jmp();
                let here = self.here();
                self.patch_all(jf, here)?;
                self.expr_to(&c.alt, t)?;
                let here = self.here();
                self.patch(j, here)?;
                self.mov(dst, t);
                self.release(m);
            }
            Expr::Update(u) => self.update(u, Some(dst))?,
            Expr::Seq(s) => self.seq(s, dst)?,
            Expr::OptChain(o) => self.opt_chain(o, dst)?,
            Expr::Assign(a) => self.assign(a, Some(dst))?,
            Expr::Call(c) => self.call(c, Some(dst))?,
            Expr::New(n) => self.new_call(n, dst)?,
            Expr::Arrow(a) => self.arrow_expr(a, dst, None)?,
            Expr::Fn(f) => self.fn_expr(f, dst, None)?,
            Expr::Class(c) => self.class_expr(c, dst, None)?,
            Expr::This(t) => self.this_to(dst, t.span)?,
            Expr::SuperProp(sp) => self.super_prop(sp, dst)?,
            Expr::MetaProp(mp) => self.meta_prop(mp, dst)?,
            Expr::Yield(y) => self.yield_expr(y, dst)?,
            Expr::Await(a) => self.await_expr(a, dst)?,
            // A getter a table names, its body put here behind its guard, the read as written the
            // slow path (`inline`).
            Expr::Member(mem)
                if let MemberProp::Ident(id) = &mem.prop
                    && let Some((t, f)) = self.getter_inline(id) =>
            {
                let m = self.mark();
                let obj = self.expr_any(&mem.obj)?;
                let atom = intern(id.sym.as_str());
                if !self.inline_getter(dst, obj, atom, &t, f, mem.span)? {
                    self.get_prop(dst, obj, atom);
                }
                self.release(m);
            }
            Expr::Member(mem) => {
                let m = self.mark();
                // The key is evaluated after the object: an assignment in it must not change
                // the object already read (`a[(a = b)[0]]` reads the old `a`).
                let key: Vec<&Expr> = match &mem.prop {
                    MemberProp::Computed(c) => vec![&*c.expr],
                    _ => Vec::new(),
                };
                let obj = self.stable(&mem.obj, &key)?;
                self.member_read(dst, obj, mem)?;
                self.release(m);
            }
            Expr::TaggedTpl(t) => self.tagged(t, dst)?,
            Expr::Object(o) => self.object_lit(o, dst)?,
            Expr::Array(arr) if arr.elems.iter().flatten().any(|el| el.spread.is_some()) => self.spread_literal(arr, dst)?,
            Expr::Array(arr) => self.array_lit_in(arr, dst, None)?,
            // `#x` is valid only before `in` (`in_op`) and after `.` (a member).
            Expr::PrivateName(n) => return Err(self.bare_private(n)),
            other => return Err(self.err(other.span(), "expression is not supported yet")),
        }
        Ok(())
    }

    /// Whether `e` is compiled in a converting tree as part of it (`convert`): a typed operation, a
    /// variable, a literal, a gate, a converting read, a numeric call.
    fn keeps_conv(&self, e: &Expr) -> bool {
        use BinaryOp::*;
        let typed = || self.ety(e) != ETy::Dyn;
        match e {
            Expr::Bin(b) => (matches!(b.op, Add | Sub | Mul | Div | Mod | BitAnd | BitOr | BitXor | LShift | RShift | ZeroFillRShift) && typed()) || self.guard_of(e).is_some(),
            Expr::Unary(u) => matches!(u.op, UnaryOp::Minus | UnaryOp::Tilde) && typed(),
            Expr::Cond(_) | Expr::Seq(_) => typed(),
            Expr::Ident(_) | Expr::Lit(Lit::Num(_)) => true,
            // A host import's typed call stays one: its type here counted its arguments as the
            // tree reads them (converted), so they are compiled in the tree (`host_call`).
            Expr::Call(c) => self.gate(c).is_some() || self.numeric_call(e).is_some() || self.guard_of(e).is_some() || self.num_read(e) || self.host_call_ty(c).is_some_and(|t| t != Ty::Dyn),
            Expr::Member(_) => self.guard_of(e).is_some() || self.elem_of(e).is_some() || self.num_prop(e),
            _ => false,
        }
    }
    /// An array literal without a spread into `dst`; `place`: the typed place of its elements (the
    /// literal is the value of a place declared `T[]`, `T` an object type with typed properties),
    /// where each element that is an object literal is made in `T`'s layout (`object_lit_in`).
    pub(super) fn array_lit_in(&mut self, arr: &ArrayLit, dst: usize, place: Option<&LiteralPlace>) -> R<()> {
        // Constants only: one instruction that copies the values (`NewArrK`).
        if let Some(values) = self.constant_elements(arr) {
            let t = self.array_template(values)?;
            self.emit(enc_abx(Op::NewArrK, dst as u32, t));
            return Ok(());
        }
        let m = self.mark();
        // A short literal is made from its elements in consecutive registers. A long one
        // (a table of data) would take a register per element, of the 250 a function
        // has: its first elements make the array and the rest are appended one by one.
        const AT_ONCE: usize = 32;
        let n = arr.elems.len();
        let head = if n > 2 * AT_ONCE { AT_ONCE } else { n };
        // A local is written only once the literal is whole.
        let whole = head == n && arr.elems.iter().all(Option::is_some);
        let t = if self.is_local_reg(dst) && !whole { self.alloc(1, arr.span)? } else { dst };
        let h = self.mark();
        let first = self.alloc(head.max(1), arr.span)?;
        for (i, el) in arr.elems[..head].iter().enumerate() {
            match el {
                Some(el) => self.element_to(&el.expr, first + i, place)?,
                // A hole (`[a, , b]`): a place in the new array that is then deleted.
                None => {
                    self.emit(enc_abc(Op::LoadPrim, (first + i) as u32, 0, 0));
                }
            }
        }
        self.emit(enc_abc(Op::NewArr, t as u32, first as u32, head as u32));
        self.release(h);
        for el in &arr.elems[head..] {
            let h = self.mark();
            let r = match el {
                Some(el) if place.is_some() && matches!(unparen(&el.expr), Expr::Object(_)) => {
                    let r = self.alloc(1, arr.span)?;
                    self.element_to(&el.expr, r, place)?;
                    r
                }
                Some(el) => self.expr_any(&el.expr)?,
                None => {
                    let r = self.alloc(1, arr.span)?;
                    self.emit(enc_abc(Op::LoadPrim, r as u32, 0, 0));
                    r
                }
            };
            self.emit(enc_abc(Op::ArrPush, t as u32, r as u32, 0));
            self.release(h);
        }
        for (i, el) in arr.elems.iter().enumerate() {
            if el.is_none() {
                let h = self.mark();
                let ix = self.alloc(2, arr.span)?;
                self.load_num(ix, i as f64)?;
                self.emit(enc_abc(Op::DelElem, (ix + 1) as u32, t as u32, ix as u32));
                self.release(h);
            }
        }
        self.mov(dst, t);
        self.release(m);
        Ok(())
    }

    /// An element of an array literal into `dst` (`array_lit_in`).
    fn element_to(&mut self, e: &Expr, dst: usize, place: Option<&LiteralPlace>) -> R<()> {
        match (place, unparen(e)) {
            (Some(p), Expr::Object(o)) => self.object_lit_in(o, dst, Some(p.clone())),
            _ => self.expr_to(e, dst),
        }
    }


    /// The values of an array literal whose elements are all constants no heap value holds
    /// (numbers, booleans, null, undefined, and a minifier's `!0`, `!1`, `void 0`), with no hole
    /// and at least `TEMPLATE_MIN` of them: an array template's (`NewArrK`). Evaluating such an
    /// element does nothing, so the copy is the literal. A shorter literal is built as before.
    fn constant_elements(&self, arr: &ArrayLit) -> Option<Vec<Value>> {
        if arr.elems.len() < TEMPLATE_MIN {
            return None;
        }
        let mut values = Vec::with_capacity(arr.elems.len());
        for el in &arr.elems {
            let el = el.as_ref()?;
            if el.spread.is_some() {
                return None;
            }
            values.push(self.constant_element(&el.expr)?);
        }
        Some(values)
    }

    fn constant_element(&self, e: &Expr) -> Option<Value> {
        self.const_prim(e).or_else(|| Some(self.num_value(e)?.1))
    }

    /// `dst = R[obj].prop`, `dst = R[obj][expr]` or `dst = R[obj].#name` (`private`). The caller
    /// owns the mark.
    pub(super) fn get_member(&mut self, dst: usize, obj: usize, prop: &MemberProp) -> R<()> {
        match prop {
            MemberProp::Ident(id) => self.get_prop(dst, obj, intern(id.sym.as_str())),
            MemberProp::Computed(c) => match unparen(&c.expr) {
                Expr::Lit(Lit::Str(st)) => match literal_key(st) {
                    Ok(atom) => self.get_prop(dst, obj, atom),
                    Err(n) => self.get_index(dst, obj, n as f64, c.span)?,
                },
                e => match self.num_of(e) {
                    Some(n) => self.get_index(dst, obj, n, c.span)?,
                    None => {
                        let ix = self.key_any(e)?;
                        self.emit(enc_abc(Op::GetElem, dst as u32, obj as u32, ix as u32));
                    }
                },
            },
            MemberProp::PrivateName(n) => self.private_get(dst, obj, n)?,
        }
        Ok(())
    }

    /// `dst = R[obj][n]`: an index up to 127 in the instruction (`GetElemI`, `get_elem_imm`), any
    /// other number from a register. The caller owns the mark.
    fn get_index(&mut self, dst: usize, obj: usize, n: f64, span: Span) -> R<()> {
        if (0.0..=127.0).contains(&n) && n.fract() == 0.0 {
            self.get_elem_imm(dst, obj, n as usize);
        } else {
            let ix = self.alloc(1, span)?;
            self.load_num(ix, n)?;
            self.emit(enc_abc(Op::GetElem, dst as u32, obj as u32, ix as u32));
        }
        Ok(())
    }

    /// `GetElemI dst r n`; or, when the last instruction is such a read of the element before from
    /// the same array into the register before (or a `GetElems` that ends there), that instruction
    /// grown into a `GetElems` that reads this element too: the sixteen reads of `[s[0], ...,
    /// s[15]]` in one instruction (`Mat4`'s constructor given a `Float32Array`). Only where nothing
    /// may jump between the two (`FnCtx::label`), and while the registers written are not the
    /// array's (`GetElems` reads it throughout); as `convert::get_num_imm` grows a `GetNumsF`.
    fn get_elem_imm(&mut self, dst: usize, r: usize, n: usize) {
        use tsundere_core::opcode::{a, b, c, op_of};
        let f = self.f();
        let len = f.code.len();
        if dst != r && f.last_elem != usize::MAX && f.last_elem + 1 == len && f.label < len {
            let w = f.code[len - 1];
            let (start, count) = match op_of(w) {
                Op::GetElemI => (c(w), 1),
                Op::GetElems => (c(w) & 15, (c(w) >> 4) + 1),
                _ => (usize::MAX, 0),
            };
            if b(w) == r && a(w) + count == dst && !(a(w)..dst).contains(&r) && start + count == n && n <= 15 {
                f.code[len - 1] = enc_abc(Op::GetElems, a(w) as u32, r as u32, (start | count << 4) as u32);
                return;
            }
        }
        let pos = self.emit(enc_abc(Op::GetElemI, dst as u32, r as u32, n as u32));
        self.f().last_elem = if dst != r { pos } else { usize::MAX };
    }

    /// `dst = R[obj].f` of the member `mem`, whose receiver R[obj] holds: a declared field's read
    /// (`structs::decl_field`, `get_field_decl`), else the read as written (`get_member`). The
    /// caller owns the mark.
    pub(super) fn member_read(&mut self, dst: usize, obj: usize, mem: &MemberExpr) -> R<()> {
        match self.decl_field(mem) {
            Some((atom, slot, kind)) => {
                // A field declared `f64` / `i32`: its kind with the read (`Proto::hints`: 20, 21),
                // for compiled code to take the number as one.
                let pos = self.f().code.len();
                self.get_field_decl(dst, obj, atom, slot);
                match kind {
                    Ty::F64 => self.f().hints.push((pos, 20)),
                    Ty::I32 => self.f().hints.push((pos, 21)),
                    Ty::Dyn => {}
                }
                Ok(())
            }
            None => self.get_member(dst, obj, &mem.prop),
        }
    }

    /// A declared field's read (`GetFieldD`, `interp/fields.rs`): the instruction (C the slot the
    /// compile guesses), the field's name, an empty cache.
    pub(super) fn get_field_decl(&mut self, dst: usize, obj: usize, atom: u32, slot: usize) {
        self.emit(enc_abc(Op::GetFieldD, dst as u32, obj as u32, slot as u32));
        self.emit(atom);
        self.emit(0);
        self.emit(0);
    }

    /// A declared field's write (`SetFieldD`): R[obj].name = R[val], as `get_field_decl`.
    pub(super) fn set_field_decl(&mut self, obj: usize, atom: u32, slot: usize, val: usize) {
        self.emit(enc_abc(Op::SetFieldD, obj as u32, val as u32, slot as u32));
        self.emit(atom);
        self.emit(0);
        self.emit(0);
    }

    /// The instruction and its inline-cache words.
    pub(super) fn get_prop(&mut self, dst: usize, obj: usize, atom: u32) {
        let pos = self.emit(enc_abc(Op::GetProp, dst as u32, obj as u32, 0));
        self.emit(atom);
        for _ in 0..5 {
            self.emit(0);
        }
        // A `length` takes the declared kind of its receiver's register with it, as `GetLenW` does
        // (`emit`).
        let f = self.f();
        if atom == tsundere_core::rt::ATOM_LENGTH && f.reg_hint[obj] != 0 {
            f.hints.push((pos, f.reg_hint[obj]));
        }
    }

    pub(super) fn set_prop(&mut self, obj: usize, atom: u32, val: usize) {
        self.emit(enc_abc(Op::SetProp, obj as u32, val as u32, 0));
        self.emit(atom);
        for _ in 0..5 {
            self.emit(0);
        }
    }

    /// `dst = R[l] op right`. The caller owns the mark.
    pub(super) fn binary(&mut self, op: BinaryOp, l: usize, right: &Expr, dst: usize, span: Span) -> R<()> {
        let (rr, rk, ri) = match op {
            BinaryOp::Add => (Op::Add, Some(Op::AddK), Some(Op::AddI)),
            BinaryOp::Sub => (Op::Sub, Some(Op::SubK), Some(Op::SubI)),
            BinaryOp::Mul => (Op::Mul, Some(Op::MulK), None),
            BinaryOp::Div => (Op::Div, Some(Op::DivK), None),
            BinaryOp::Mod => (Op::Mod, Some(Op::ModK), None),
            BinaryOp::BitAnd => (Op::BitAnd, None, None),
            BinaryOp::BitOr => (Op::BitOr, None, None),
            BinaryOp::BitXor => (Op::BitXor, None, None),
            BinaryOp::LShift => (Op::Shl, None, None),
            BinaryOp::RShift => (Op::Shr, None, None),
            BinaryOp::ZeroFillRShift => (Op::UShr, None, None),
            BinaryOp::Exp => (Op::Pow, None, None),
            _ => return Err(self.err(span, "binary operator is not supported yet")),
        };
        if let Some((_, v)) = self.num_value(right) {
            if let Some(ri) = ri
                && v.is_int()
                && (-128..=127).contains(&v.as_int())
            {
                self.emit(enc_abc(ri, dst as u32, l as u32, v.as_int() as u8 as u32));
                return Ok(());
            }
            if let Some(rk) = rk
                && let Some(k) = self.kidx8v(v)
            {
                self.emit(enc_abc(rk, dst as u32, l as u32, k as u32));
                return Ok(());
            }
        }
        let r = self.expr_any(right)?;
        self.emit(enc_abc(rr, dst as u32, l as u32, r as u32));
        Ok(())
    }

    fn call(&mut self, c: &CallExpr, dst: Option<usize>) -> R<()> {
        if let Callee::Super(_) = &c.callee {
            return self.super_call(c, dst);
        }
        let Callee::Expr(callee) = &c.callee else {
            return Err(self.err(c.span, "callee is not supported yet"));
        };
        if let Some(t) = self.gate(c) {
            return self.gate_call(c, t, dst);
        }
        // `(a?.b)()`: a parenthesised chain as the callee (`chain`).
        if let inner @ Expr::OptChain(_) = unparen(callee) {
            return self.paren_chain_call(c, inner, dst);
        }
        if has_spread(&c.args) {
            return self.spread_call(c, dst);
        }
        // A host's function the module imports with a typed signature, called with its typed
        // arguments (`host`).
        if let Some((slot, args, result)) = self.host_typed_call(c) {
            return self.host_call(c, slot, args, result, dst);
        }
        // A typed function trusts its arguments: exactly its parameters, each of its type.
        let typed = self.typed_callee(c).map(|(slot, sig)| (slot, sig.clone()));
        let fname = match unparen(callee) {
            Expr::Ident(id) => id.sym.to_string(),
            _ => String::new(),
        };
        // The arguments' types, one for each (none past an error the compile goes on after).
        let mut params = typed.as_ref().map(|(_, sig)| (sig.params.clone(), sig.param_keys.clone()));
        if let Some((slot, sig)) = &typed
            && sig.params.len() != c.args.len()
        {
            let blame = self.blame_fn(*slot);
            self.type_note(c.span, &format!("`{fname}` takes {} arguments", sig.params.len()), blame)?;
            params = None;
        }
        let m = self.mark();
        let n = c.args.len();
        let w = self.window(n, dst, c.span)?;
        // A member callee is a method call: the object is evaluated once, into the `this` slot.
        // `Math.f(...)` of the realm's `Math`, a function `MathF` has: the instruction after the
        // arguments, which jumps over the call as written when it computed the result.
        let math = if typed.is_none() { self.math_call(callee, n) } else { None };
        // `x.charCodeAt(i)`: the receiver and the argument, then `StrCodeAt`, which jumps over the
        // method's read and its call when the receiver is a string and it took the unit itself.
        let code_at = typed.is_none() && math.is_none() && n == 1 && matches!(unparen(callee), Expr::Member(m) if matches!(&m.prop, MemberProp::Ident(f) if f.sym == "charCodeAt"));
        let method = match unparen(callee) {
            // (`Math` itself is read where the call is made: after `MathF`.)
            Expr::Member(_) if math.is_some() => true,
            // (The method is read where the call is made: after `StrCodeAt`.)
            Expr::Member(mem) if code_at => {
                self.expr_to(&mem.obj, w + 3)?;
                true
            }
            Expr::Member(mem) => {
                self.expr_to(&mem.obj, w + 3)?;
                self.member_read(w, w + 3, mem)?;
                true
            }
            // `super.m(...)`: `this` is the receiver.
            Expr::SuperProp(sp) => {
                self.super_method(sp, w)?;
                true
            }
            other => {
                // A typed function's call reads its slot itself (`CallT`), whose closure is there
                // from before any code of the program runs: the order cannot be seen.
                if typed.is_none() {
                    self.expr_to(other, w)?;
                }
                false
            }
        };
        // An array literal the callee takes as a dense array is made dense where it is made (`fresh`).
        let dense = self.dense_args(callee, &c.args, false);
        for (i, arg) in c.args.iter().enumerate() {
            if arg.spread.is_some() {
                return Err(self.err(c.span, "spread arguments are not supported yet"));
            }
            match params.as_ref().map_or((Ty::Dyn, None), |(tys, keys)| (tys[i], keys[i])) {
                (Ty::Dyn, _) => {
                    // A literal of the type the parameter is declared with, in that type's layout.
                    // `a.push({ ... })` of an array of the type: an element's literal (`element_literal`).
                    let push = match unparen(callee) {
                        Expr::Member(m) if method && matches!(&m.prop, MemberProp::Ident(f) if f.sym == "push") => self.element_literal(&m.obj, &arg.expr),
                        _ => None,
                    };
                    match (method, self.arg_literal(callee, i, &arg.expr), push) {
                        (false, Some((o, place)), _) | (true, _, Some((o, place))) => self.placed_lit_in(o, w + 4 + i, place)?,
                        _ => self.expr_to(&arg.expr, w + 4 + i)?,
                    }
                    self.dense_arg(&dense, i, w + 4 + i)?;
                }
                (t, key) => {
                    let blame: Vec<_> = key.into_iter().collect();
                    self.targ_to(&arg.expr, w + 4 + i, t, &format!("argument {} of `{fname}`", i + 1), &blame)?
                }
            }
        }
        match (&typed, math) {
            (_, Some((f, atom))) => {
                let hit = self.emit(enc_abc(Op::MathF, w as u32, n as u32, f as u32));
                self.emit(0);
                let Expr::Member(mem) = unparen(callee) else { unreachable!("a Math call") };
                self.expr_to(&mem.obj, w + 3)?;
                self.get_prop(w, w + 3, atom);
                self.emit(enc_abc(Op::CallM, w as u32, n as u32, 0));
                let done = self.here();
                self.patch(Patch::Aux(hit), done)?;
            }
            _ if code_at => {
                let hit = self.emit(enc_abc(Op::StrCodeAt, w as u32, 0, 0));
                self.emit(0);
                let Expr::Member(mem) = unparen(callee) else { unreachable!("a method's call") };
                self.get_member(w, w + 3, &mem.prop)?;
                self.emit(enc_abc(Op::CallM, w as u32, 1, 0));
                let done = self.here();
                self.patch(Patch::Aux(hit), done)?;
            }
            (Some((slot, _)), _) if !method => {
                self.emit(enc_abx(Op::CallT, w as u32, *slot as u32));
            }
            _ => {
                // A method a table names, its body put here behind its guard, the call as written
                // the slow path (`inline`).
                let inlined = match if method { self.method_inline(callee, n) } else { None } {
                    Some((t, f)) => self.inline_method(w, n, &t, f, c.span)?,
                    None => false,
                };
                if !inlined {
                    self.emit(enc_abc(if method { Op::CallM } else { Op::Call }, w as u32, n as u32, 0));
                }
            }
        };
        if let Some(d) = dst {
            self.mov(d, w);
        }
        self.release(m);
        Ok(())
    }

    /// The number `e` is, when it is one whatever runs: a literal, a constant of the realm's `Math`
    /// (`Math.PI`: the property is read-only and the module's `Math` is never written,
    /// `math_fixed`), a module's constant of an int32 (below), and arithmetic of such (`Math.PI /
    /// 180`, `1 << 4`), folded as JS computes it. Evaluating such an expression does nothing else.
    ///
    /// A module's constant whose declaration has run where this runs (`scope::module_const`) is its
    /// number when its slot holds an int32 as its literal would be held, so that it is typed as
    /// that literal is; one of another number keeps its binding's type (an `f64`'s 2 is an `f64`, a
    /// dynamic 0.5 dynamic: an `i32` place converts those where the literal is an error), and is
    /// folded only where its value is what counts (`num_value`).
    pub(super) fn num_of(&self, e: &Expr) -> Option<f64> {
        match unparen(e) {
            Expr::Lit(Lit::Num(n)) => Some(n.value),
            Expr::Ident(_) => match self.module_const(e)? {
                (n, Ty::I32 | Ty::Dyn) if super::typed::int_lit(n).is_some() => Some(n),
                _ => None,
            },
            Expr::Unary(u) if u.op == UnaryOp::Minus => self.num_of(&u.arg).map(|v| -v),
            Expr::Unary(u) if u.op == UnaryOp::Plus => self.num_of(&u.arg),
            Expr::Bin(b) => super::typed::fold(b.op, self.num_of(&b.left)?, self.num_of(&b.right)?),
            Expr::Member(m) => {
                let (Expr::Ident(o), MemberProp::Ident(f)) = (unparen(&m.obj), &m.prop) else { return None };
                if !self.math_fixed || o.sym != "Math" || !matches!(self.find("Math"), Some((l, _)) if l.kind == super::scope::Kind::Global) {
                    return None;
                }
                MATH_NUMBERS.iter().find(|(n, _)| *n == f.sym.as_str()).map(|(_, v)| *v)
            }
            _ => None,
        }
    }

    /// The number `e` is when reading it runs nothing (`num_of`) and the value it is read as: a
    /// literal's (`Value::literal`), or a module's constant's as its slot holds it
    /// (`scope::module_const`: an `f64`'s 2 is a double), also one `num_of` leaves typed as its
    /// binding. For the forms that take a number from the constant table.
    pub(super) fn num_value(&self, e: &Expr) -> Option<(f64, Value)> {
        if let Some((n, ty)) = self.module_const(e) {
            return Some((n, super::scope::slot_value(n, ty)));
        }
        self.num_of(e).map(|n| (n, Value::literal(n)))
    }

    /// `dst = +Math.f(...)` for a call of a function `MathF` has whose result flows into typed
    /// code (`convert`, `numeric_call`): the arguments, then `MathNF`, which computes the double
    /// into `dst` and jumps over the rest; then the call as written and its `ToF64`, as
    /// `as_written_then` compiles them. A lone argument that is a variable in a register is read
    /// from there, and moved into the window only after the instruction, for the call. `false`,
    /// with nothing emitted: no such call.
    pub(super) fn math_num(&mut self, e: &Expr, dst: usize) -> R<bool> {
        let Expr::Call(c) = unparen(e) else { return Ok(false) };
        let Callee::Expr(callee) = &c.callee else { return Ok(false) };
        let n = c.args.len();
        if has_spread(&c.args) {
            return Ok(false);
        }
        let Some((f, atom)) = self.math_call(callee, n) else { return Ok(false) };
        let Expr::Member(mem) = unparen(callee) else { unreachable!("a Math call") };
        let was = core::mem::replace(&mut self.conv_view, false);
        let m = self.mark();
        let done = (|| {
            let w = self.window(n, None, c.span)?;
            let own = match (n, c.args.first().map(|a| unparen(&a.expr))) {
                (1, Some(Expr::Ident(id))) if !self.in_tdz(id.sym.as_str()) => match self.resolve(id.sym.as_str()) {
                    Some(super::scope::Resolved::Reg(r)) => Some(r),
                    _ => None,
                },
                _ => None,
            };
            if own.is_none() {
                for (i, arg) in c.args.iter().enumerate() {
                    self.expr_to(&arg.expr, w + 4 + i)?;
                }
            }
            let hit = self.emit(enc_abc(Op::MathNF, dst as u32, own.unwrap_or(w + 4) as u32, f as u32));
            self.emit(0);
            if own.is_some() {
                self.expr_to(&c.args[0].expr, w + 4)?;
            }
            self.expr_to(&mem.obj, w + 3)?;
            self.get_prop(w, w + 3, atom);
            self.emit(enc_abc(Op::CallM, w as u32, n as u32, 0));
            self.emit(enc_abc(Op::ToF64, dst as u32, w as u32, 0));
            let done = self.here();
            self.patch(Patch::Aux(hit), done)
        })();
        self.release(m);
        self.conv_view = was;
        done.map(|_| true)
    }

    /// The function of `MathF` and its name's atom, when `callee` is `Math.f` of the realm's
    /// `Math` and `MathF` has `f` of `n` arguments (`interp/math.rs`).
    pub(super) fn math_call(&self, callee: &Expr, n: usize) -> Option<(usize, u32)> {
        let Expr::Member(m) = unparen(callee) else { return None };
        let MemberProp::Ident(f) = &m.prop else { return None };
        let Expr::Ident(o) = unparen(&m.obj) else { return None };
        if o.sym != "Math" || !matches!(self.find("Math"), Some((l, _)) if l.kind == super::scope::Kind::Global) {
            return None;
        }
        let id = tsundere_core::interp::math_fn(f.sym.as_str(), n)?;
        Some((id, intern(f.sym.as_str())))
    }

    /// A call window for `n` arguments at the top of the temporaries. The caller owns the mark.
    pub(super) fn window(&mut self, n: usize, dst: Option<usize>, span: Span) -> R<usize> {
        let m = self.mark();
        // A fresh temporary on top can be the window's first register: nothing reads it before
        // the call writes the result there.
        if matches!(dst, Some(d) if d + 1 == m && !self.is_local_reg(d)) {
            self.alloc(3 + n, span)?;
            Ok(m - 1)
        } else {
            self.alloc(4 + n, span)
        }
    }

    /// The register `New` keeps its object in and `NewEnd` leaves the result in, for a `new`
    /// whose value goes to `dst`: `dst` itself when it is a temporary, which nothing reads before
    /// the expression ends. A local is not written until then (a constructor that throws leaves
    /// it as it was, for a `catch` to read), so its `new` gets a temporary. The caller owns the
    /// mark and allocates the window after this.
    pub(super) fn new_save(&mut self, dst: usize, span: Span) -> R<usize> {
        if self.is_local_reg(dst) { self.alloc(1, span) } else { Ok(dst) }
    }

    /// `new F(args)`: the window of a call, then `NewSelf`, which copies F to the `this` slot as
    /// the new target (`objects::construct_self`); a register below the window keeps the object
    /// it makes.
    fn new_call(&mut self, e: &NewExpr, dst: usize) -> R<()> {
        let args = e.args.as_deref().unwrap_or(&[]);
        if has_spread(args) {
            return self.spread_new(e, dst);
        }
        let m = self.mark();
        let save = self.new_save(dst, e.span)?;
        let w = self.window(args.len(), None, e.span)?;
        self.expr_to(&e.callee, w)?;
        let dense = self.dense_args(&e.callee, args, true);
        for (i, arg) in args.iter().enumerate() {
            if arg.spread.is_some() {
                return Err(self.err(e.span, "spread arguments are not supported yet"));
            }
            self.expr_to(&arg.expr, w + 4 + i)?;
            self.dense_arg(&dense, i, w + 4 + i)?;
        }
        // A class whose constructor only stores its arguments: no call (`fresh`).
        match self.new_struct_site(&e.callee, args, &dense) {
            Some(site) => self.new_struct(w, args.len(), save, site)?,
            None => self.construct_self(w, args.len(), save),
        }
        self.mov(dst, save);
        self.release(m);
        Ok(())
    }
}
