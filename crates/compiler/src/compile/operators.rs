//! The operators of the rest of the expression language: `??`, the logical assignments `&&=` /
//! `||=` / `??=`, the comma operator, `void`, and `==` / `!=` (`**` is an ordinary binary
//! operator: `expr::binary`, the VM's `Pow`). Each has the static type "dynamic" (`typed::ety`):
//! a typed place takes its value only through a gate.
//!
//! `a ?? b` is `a || b` on "neither undefined nor null" (`JmpNotNil`): it writes early, so it goes
//! through a temporary when its destination is a named local, as `||` does.
//!
//! `x op= e` (`&&=`, `||=`, `??=`) reads its target once and evaluates and stores `e` only when
//! the test lets it; its value is the target's value afterwards. A member target's object and key
//! are evaluated once (`member_place`). A typed (`f64` / `i32`) variable is rejected as the
//! target: the value it may receive is `e`'s, which has no proven type (`ety` says dynamic for
//! the whole expression). A `const` target is a compile error, as for `=`, although JS raises
//! only when the assignment happens.
//!
//! `==` / `!=` against `null` or `undefined` written in the source (or `void 0`) is the nullish
//! test (`x == null` holds for exactly undefined and null); anything else is `JLooseEq` /
//! `JLooseNe`, the VM's IsLooselyEqual, which ends the program where it would need ToPrimitive
//! of an object.

use tsundere_core::Value;
use tsundere_core::opcode::{Op, enc_abc};
use swc_common::Spanned;
use swc_ecma_ast::*;

use super::expr::assigns_to;
use super::scope::Resolved;
use super::typed::Ty;
use super::{Compiler, Patch, R};

impl Compiler {
    /// `a ?? b` into `dst`.
    pub(super) fn nullish(&mut self, b: &BinExpr, dst: usize) -> R<()> {
        let m = self.mark();
        let t = if self.is_local_reg(dst) { self.alloc(1, b.span)? } else { dst };
        self.expr_to(&b.left, t)?;
        let pos = self.emit(enc_abc(Op::JmpNotNil, t as u32, 0, 0));
        self.emit(0);
        self.expr_to(&b.right, t)?;
        let here = self.here();
        self.patch(Patch::Aux(pos), here)?;
        self.mov(dst, t);
        self.release(m);
        Ok(())
    }

    /// The jump over the assignment of `x op= e` when the value in `r` decides.
    fn logical_skip(&mut self, op: AssignOp, r: usize) -> Patch {
        let jump = match op {
            AssignOp::AndAssign => Op::JmpIfNot,
            AssignOp::OrAssign => Op::JmpIf,
            _ => Op::JmpNotNil,
        };
        let pos = self.emit(enc_abc(jump, r as u32, 0, 0));
        self.emit(0);
        Patch::Aux(pos)
    }

    /// `x &&= e`, `x ||= e`, `x ??= e`.
    pub(super) fn logical_assign(&mut self, a: &AssignExpr, dst: Option<usize>) -> R<()> {
        let m = self.mark();
        match &a.left {
            AssignTarget::Simple(SimpleAssignTarget::Member(_) | SimpleAssignTarget::SuperProp(_)) => {
                let (obj, key) = self.assign_place(&a.left, &[&a.right])?.unwrap();
                let (t, key) = self.place_read(obj, key, a.span)?;
                let skip = self.logical_skip(a.op, t);
                self.expr_to(&a.right, t)?;
                self.place_set(obj, &key, t)?;
                let here = self.here();
                self.patch(skip, here)?;
                if let Some(d) = dst {
                    self.mov(d, t);
                }
            }
            AssignTarget::Simple(SimpleAssignTarget::Ident(id)) => {
                let name = id.id.sym.as_str();
                self.check_use(name, id.id.span)?;
                self.check_assign(name, id.id.span)?;
                let ty = self.var_ty(name);
                if ty != Ty::Dyn {
                    let op = a.op.as_str();
                    let msg = format!("`{name}` is {}: `{op}` cannot assign it (its value is dynamic); write an `if`", ty.name());
                    let blame = self.blame_var(name);
                    return Err(self.type_error(a.span, &msg, blame));
                }
                if self.in_tdz(name) {
                    self.throw_tdz(name, id.id.span)?;
                    if let Some(d) = dst {
                        self.emit(enc_abc(Op::LoadPrim, d as u32, 0, 0));
                    }
                    self.release(m);
                    return Ok(());
                }
                match self.resolve(name) {
                    Some(Resolved::Reg(r)) => {
                        let skip = self.logical_skip(a.op, r);
                        self.expr_to_named(&a.right, r, name)?;
                        let here = self.here();
                        self.patch(skip, here)?;
                        if let Some(d) = dst {
                            self.mov(d, r);
                        }
                    }
                    Some(loc) => {
                        let t = self.alloc(1, a.span)?;
                        self.load_var(t, loc)?;
                        let skip = self.logical_skip(a.op, t);
                        self.expr_to_named(&a.right, t, name)?;
                        self.store_var(loc, t)?;
                        let here = self.here();
                        self.patch(skip, here)?;
                        if let Some(d) = dst {
                            self.mov(d, t);
                        }
                    }
                    None => return Err(self.err(a.span, &format!("`{name}` is not defined"))),
                }
            }
            _ => return Err(self.err(a.span, "assignment target is not supported yet")),
        }
        self.release(m);
        Ok(())
    }

    /// `a, b, c`: every part for its effects, the last into `dst`. Each part is a statement's
    /// (a minifier's `return a(), b`): its position.
    pub(super) fn seq(&mut self, s: &SeqExpr, dst: usize) -> R<()> {
        let (last, first) = s.exprs.split_last().unwrap();
        for e in first {
            self.position(e.span().lo);
            self.discard(e)?;
        }
        self.position(last.span().lo);
        self.expr_to(last, dst)
    }

    /// `void e` (`void 0` is a constant: `expr_to`).
    pub(super) fn void(&mut self, u: &UnaryExpr, dst: usize) -> R<()> {
        self.discard(&u.arg)?;
        self.emit(enc_abc(Op::LoadPrim, dst as u32, 0, 0));
        Ok(())
    }

    /// `a == b` / `a != b` as a condition (`cond`): jumps taken when its truth equals `when`.
    pub(super) fn loose_compare(&mut self, b: &BinExpr, when: bool) -> R<Vec<Patch>> {
        let eq = b.op == BinaryOp::EqEq;
        // `typeof x == "number"`: `typeof` gives a string, so it is the strict comparison.
        if let Some((x, t)) = super::cond::typeof_cmp(b) {
            return self.typeof_test(x, t, eq == when);
        }
        let m = self.mark();
        // `x == null`, `undefined == x`: the nullish test. The literal side has no effect.
        let other = if self.is_nil(&b.right) {
            Some(&b.left)
        } else if self.is_nil(&b.left) {
            Some(&b.right)
        } else {
            None
        };
        let pos = match other {
            Some(x) => {
                let r = self.expr_any(x)?;
                let op = if eq == when { Op::JmpNil } else { Op::JmpNotNil };
                self.emit(enc_abc(op, r as u32, 0, 0))
            }
            None => {
                let l = self.operand(&b.left, &b.right)?;
                let r = self.expr_any(&b.right)?;
                let op = if eq == when { Op::JLooseEq } else { Op::JLooseNe };
                self.emit(enc_abc(op, l as u32, r as u32, 0))
            }
        };
        self.emit(0);
        self.release(m);
        Ok(vec![Patch::Aux(pos)])
    }

    /// `null`, or `undefined` where the name is not shadowed (or a minifier's `void 0`).
    fn is_nil(&self, e: &Expr) -> bool {
        matches!(self.const_prim(e), Some(v) if v == Value::NULL || v == Value::UNDEFINED)
    }
}

/// Whether `e` can assign the local `name`: the forms of this module and `chain` (`expr::assigns_to`
/// asks).
pub(super) fn assigns_to_more(e: &Expr, name: &str) -> Option<bool> {
    Some(match e {
        Expr::Seq(s) => s.exprs.iter().any(|e| assigns_to(e, name)),
        Expr::OptChain(o) => match &*o.base {
            OptChainBase::Member(m) => {
                assigns_to(&m.obj, name)
                    || match &m.prop {
                        MemberProp::Computed(c) => assigns_to(&c.expr, name),
                        _ => false,
                    }
            }
            OptChainBase::Call(c) => assigns_to(&c.callee, name) || c.args.iter().any(|a| assigns_to(&a.expr, name)),
        },
        _ => return None,
    })
}
