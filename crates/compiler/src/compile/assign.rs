//! Assignments and updates: `=`, `op=`, `++` / `--` on a variable (a register, a cell, a module
//! slot or an upvalue) or on a member. A member target is evaluated once (`member_place`), then
//! read and written through the same place.
//!
//! A variable in a register is computed in place: `x = e` evaluates `e` straight into `x`'s
//! register, which `expr_to`'s rule (`dst` is written only by the last instruction) makes safe,
//! and `x op= e` copies `x` first when `e` assigns it (see `expr`). A typed variable goes through
//! `typed_assign` / `incr_ty` (`typed`); on an `i32`, `++` / `--` is accepted only as a proven
//! loop counter step (`counter`).
//!
//! The value of `x++` / `x--` is the old value converted with ToNumber (`"5"++` is 5). A target
//! in its temporal dead zone (`scope`) throws where JS does: `x = e` after evaluating `e`, `x op=
//! e` and `x++` before anything. A `const` target is a compile error (`check_assign`).

use tsundere_core::opcode::{Op, enc_abc};
use tsundere_core::build::intern;
use swc_common::Span;
use swc_ecma_ast::*;

use super::expr::{assigns_to, unparen};
use super::private::PrivRef;
use super::scope::Resolved;
use super::strings::literal_key;
use super::typed::Ty;
use super::{Compiler, R};

/// The key of a member a write goes to (`member_place`).
pub(super) enum Key {
    /// A name.
    Atom(u32),
    /// A declared field (`structs::decl_field`): its name, the slot the compile guesses, and
    /// whether a write of any value is `SetFieldD` (a field of no number kind: a typed one's write
    /// converts, which `SetPropNum` does).
    Decl { atom: u32, slot: usize, any: bool },
    /// A key in a register.
    Reg(usize),
    /// A private name (`private`).
    Private(PrivRef),
    /// A `super` reference (`class::super_place`): the place's register is its base, `this` the
    /// receiver's register, `word` the key word of `GetRecv` / `SetRecv`.
    Super { this: usize, word: u32 },
}

impl Compiler {
    /// Where a member assignment writes: the object register and its key. The caller owns the
    /// mark.
    ///
    /// `then`: what is evaluated between here and the write (the right side). The object and the
    /// key are read now, so a variable among them that `then` assigns is copied first.
    pub(super) fn member_place(&mut self, mem: &MemberExpr, then: &[&Expr]) -> R<(usize, Key)> {
        let key_expr = match &mem.prop {
            MemberProp::Computed(c) => Some(unparen(&c.expr)),
            _ => None,
        };
        let after_obj: Vec<&Expr> = key_expr.into_iter().chain(then.iter().copied()).collect();
        let obj = self.stable(&mem.obj, &after_obj)?;
        if let Some((atom, slot, kind)) = self.decl_field(mem) {
            return Ok((obj, Key::Decl { atom, slot, any: kind == Ty::Dyn }));
        }
        let key = match &mem.prop {
            MemberProp::Ident(id) => Key::Atom(intern(id.sym.as_str())),
            MemberProp::Computed(c) => match unparen(&c.expr) {
                Expr::Lit(Lit::Str(st)) => match literal_key(st) {
                    Ok(atom) => Key::Atom(atom),
                    Err(n) => {
                        let t = self.alloc(1, c.span)?;
                        self.load_num(t, n as f64)?;
                        Key::Reg(t)
                    }
                },
                e if matches!(e, Expr::Bin(_)) => Key::Reg(self.key_any(e)?),
                e => Key::Reg(self.stable(e, then)?),
            },
            MemberProp::PrivateName(n) => Key::Private(self.private(n)?),
        };
        Ok((obj, key))
    }

    pub(super) fn place_get(&mut self, dst: usize, obj: usize, key: &Key) -> R<()> {
        match key {
            Key::Atom(atom) => self.get_prop(dst, obj, *atom),
            Key::Decl { atom, slot, .. } => self.get_field_decl(dst, obj, *atom, *slot),
            Key::Reg(ix) => {
                self.emit(enc_abc(Op::GetElem, dst as u32, obj as u32, *ix as u32));
            }
            Key::Private(r) => self.private_read(dst, obj, r)?,
            Key::Super { this, word } => {
                self.emit(enc_abc(Op::GetRecv, dst as u32, obj as u32, *this as u32));
                self.emit(*word);
            }
        }
        Ok(())
    }

    pub(super) fn place_set(&mut self, obj: usize, key: &Key, val: usize) -> R<()> {
        match key {
            Key::Atom(atom) => self.set_prop(obj, *atom, val),
            Key::Decl { atom, slot, any: true } => self.set_field_decl(obj, *atom, *slot, val),
            Key::Decl { atom, .. } => self.set_prop(obj, *atom, val),
            Key::Reg(ix) => {
                self.emit(enc_abc(Op::SetElem, obj as u32, *ix as u32, val as u32));
            }
            Key::Private(r) => self.private_write(obj, r, val)?,
            Key::Super { this, word } => {
                self.emit(enc_abc(Op::SetRecv, obj as u32, *this as u32, val as u32));
                self.emit(*word);
            }
        }
        Ok(())
    }

    /// The read of a place that is written after it (`op=`, `++`, a logical assignment), into a
    /// new temporary: the value, and the key the write takes. A key in a register is converted by
    /// the read (`GetElemKey`, into the register after the value's), so that ToPropertyKey of an
    /// object runs once, as the reference keeps the key it converted (GetValue, PutValue). The
    /// caller owns the mark.
    pub(super) fn place_read(&mut self, obj: usize, key: Key, span: Span) -> R<(usize, Key)> {
        if let Key::Reg(ix) = key {
            let t = self.alloc(2, span)?;
            self.emit(enc_abc(Op::GetElemKey, t as u32, obj as u32, ix as u32));
            return Ok((t, Key::Reg(t + 1)));
        }
        let t = self.alloc(1, span)?;
        self.place_get(t, obj, &key)?;
        Ok((t, key))
    }

    /// The place of a target that is a member or a `super` property (`member_place`,
    /// `class::super_place`), `None` (nothing evaluated) for any other. The caller owns the mark.
    pub(super) fn target_place(&mut self, target: &Expr, then: &[&Expr]) -> R<Option<(usize, Key)>> {
        Ok(match unparen(target) {
            Expr::Member(mem) => Some(self.member_place(mem, then)?),
            Expr::SuperProp(sp) => Some(self.super_place(sp)?),
            _ => None,
        })
    }

    /// `target_place` of an assignment's left side.
    pub(super) fn assign_place(&mut self, left: &AssignTarget, then: &[&Expr]) -> R<Option<(usize, Key)>> {
        Ok(match left {
            AssignTarget::Simple(SimpleAssignTarget::Member(mem)) => Some(self.member_place(mem, then)?),
            AssignTarget::Simple(SimpleAssignTarget::SuperProp(sp)) => Some(self.super_place(sp)?),
            AssignTarget::Simple(SimpleAssignTarget::Paren(p)) => self.target_place(&p.expr, then)?,
            _ => None,
        })
    }

    /// The name an assignment's left side is, and whether an anonymous function assigned to it
    /// takes the name (NamedEvaluation: not through parentheses, `(f) = function () {}`).
    fn assign_name(left: &AssignTarget) -> Option<(&Ident, bool)> {
        match left {
            AssignTarget::Simple(SimpleAssignTarget::Ident(id)) => Some((&id.id, true)),
            AssignTarget::Simple(SimpleAssignTarget::Paren(p)) => match unparen(&p.expr) {
                Expr::Ident(id) => Some((id, false)),
                _ => None,
            },
            _ => None,
        }
    }

    /// A `+=`'s left operand, the place's value read into `r`: the place's declared kind
    /// (`declared_kind`), for its sum's (`emit`). Any other operator's reads none.
    fn target_kind(&mut self, left: &AssignTarget, op: BinaryOp, r: usize) {
        if op != BinaryOp::Add {
            return;
        }
        let kind = match left {
            AssignTarget::Simple(SimpleAssignTarget::Ident(id)) => self.declared_kind(&Expr::Ident(id.id.clone())),
            AssignTarget::Simple(SimpleAssignTarget::Paren(p)) => self.declared_kind(&p.expr),
            AssignTarget::Simple(SimpleAssignTarget::Member(m)) => self.declared_kind(&Expr::Member(m.clone())),
            _ => 0,
        };
        self.f().reg_hint[r] = kind;
    }

    /// The throw of a variable target in its dead zone; `dst`, never reached, still gets a value.
    fn tdz_target(&mut self, name: &str, span: Span, dst: Option<usize>) -> R<()> {
        self.throw_tdz(name, span)?;
        if let Some(d) = dst {
            self.emit(enc_abc(Op::LoadPrim, d as u32, 0, 0));
        }
        Ok(())
    }

    pub(super) fn assign(&mut self, a: &AssignExpr, dst: Option<usize>) -> R<()> {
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
            AssignOp::ExpAssign => Some(BinaryOp::Exp),
            AssignOp::AndAssign | AssignOp::OrAssign | AssignOp::NullishAssign => return self.logical_assign(a, dst),
        };
        self.check_dense_write(&a.left)?;
        // A typed field written with a typed value, an element of a predicted dense or typed
        // array (`structs`).
        if self.field_store(a, op, dst)? || self.elem_store(a, op, dst)? {
            return Ok(());
        }
        let m = self.mark();
        if let Some((obj, key)) = self.assign_place(&a.left, &[&a.right])? {
            let val = match op {
                None => {
                    // `a[i] = { ... }` of an array of the type: an element's literal
                    // (`element_literal`), made in the type's layout.
                    let lit = match &a.left {
                        AssignTarget::Simple(SimpleAssignTarget::Member(m)) if matches!(m.prop, MemberProp::Computed(_)) => self.element_literal(&m.obj, &a.right),
                        _ => None,
                    };
                    let val = match lit {
                        Some((o, place)) => {
                            let t = self.alloc(1, o.span())?;
                            self.placed_lit_in(o, t, place)?;
                            t
                        }
                        None => self.expr_any(&a.right)?,
                    };
                    // A class's field declared `f64[]` / `i32[]` makes the array stored dense.
                    if let AssignTarget::Simple(SimpleAssignTarget::Member(m)) = &a.left
                        && let MemberProp::Ident(f) = &m.prop
                    {
                        let dense = self.dense_member(&m.obj, f.sym.as_str());
                        self.dense_store(val, dense);
                    }
                    val
                }
                Some(op) => {
                    let (t, key) = self.place_read(obj, key, a.span)?;
                    self.target_kind(&a.left, op, t);
                    self.binary(op, t, &a.right, t, a.span)?;
                    self.place_set(obj, &key, t)?;
                    if let Some(d) = dst {
                        self.mov(d, t);
                    }
                    self.release(m);
                    return Ok(());
                }
            };
            self.place_set(obj, &key, val)?;
            if let Some(d) = dst {
                self.mov(d, val);
            }
            self.release(m);
            return Ok(());
        }
        if let AssignTarget::Pat(p) = &a.left
            && op.is_none()
        {
            return self.assign_pattern(p, &a.right, dst);
        }
        let Some((id, named)) = Self::assign_name(&a.left) else {
            return Err(self.err(a.span, "assignment target is not supported yet"));
        };
        let name = id.sym.as_str();
        self.check_use(name, id.span)?;
        self.check_assign(name, id.span)?;
        if self.in_tdz(name) {
            if op.is_none() {
                let m = self.mark();
                let t = self.alloc(1, a.span)?;
                self.expr_to(&a.right, t)?;
                self.release(m);
            }
            return self.tdz_target(name, id.span, dst);
        }
        let ty = self.var_ty(name);
        if ty != Ty::Dyn && op == Some(BinaryOp::Exp) {
            let t = ty.name();
            let blame = self.blame_var(name);
            return Err(self.type_error(a.span, &format!("`{name}` is {t}, but `**` gives a dynamic value: write `{name} = {t}({name} ** e)`"), blame));
        }
        if ty != Ty::Dyn {
            return self.typed_assign(a, op, name, ty, dst);
        }
        let m = self.mark();
        // A variable declared `f64[]` / `i32[]` makes the array stored into it dense.
        let dense = if op.is_none() { self.dense_var(name) } else { None };
        if dense.is_some() {
            self.check_dense_literal(&a.right)?;
        }
        match self.resolve(name) {
            Some(Resolved::Reg(r)) => {
                let numeric = self.find(name).is_some_and(|(l, _)| l.inf.numeric) && self.plain_arith(&a.right);
                match op {
                    // A dynamic number of integer arithmetic (`infer::Decided::numeric`).
                    None if numeric => self.int_arith_to(&a.right, r)?,
                    None if named => self.expr_to_named(&a.right, r, name)?,
                    None => self.expr_to(&a.right, r)?,
                    Some(op) => {
                        let l = if assigns_to(&a.right, name) {
                            let t = self.alloc(1, a.span)?;
                            self.mov(t, r);
                            t
                        } else {
                            r
                        };
                        self.target_kind(&a.left, op, l);
                        self.binary(op, l, &a.right, r, a.span)?;
                    }
                }
                self.dense_store(r, dense);
                if let Some(d) = dst {
                    self.mov(d, r);
                }
            }
            Some(loc) => {
                let t = self.alloc(1, a.span)?;
                match op {
                    None if named => self.expr_to_named(&a.right, t, name)?,
                    None => self.expr_to(&a.right, t)?,
                    Some(op) => {
                        self.load_var(t, loc)?;
                        self.target_kind(&a.left, op, t);
                        self.binary(op, t, &a.right, t, a.span)?;
                    }
                }
                self.dense_store(t, dense);
                self.store_var(loc, t)?;
                if let Some(d) = dst {
                    self.mov(d, t);
                }
            }
            None => return Err(self.err(a.span, &format!("`{name}` is not defined"))),
        }
        self.release(m);
        Ok(())
    }

    pub(super) fn update(&mut self, u: &UpdateExpr, dst: Option<usize>) -> R<()> {
        let op = if u.op == UpdateOp::PlusPlus { Op::AddI } else { Op::SubI };
        // Where the old value goes: the value of a postfix update that is used.
        let old = dst.filter(|_| !u.prefix);
        let m = self.mark();
        if let Some((obj, key)) = self.target_place(&u.arg, &[])? {
            let (t, key) = self.place_read(obj, key, u.span)?;
            match old {
                // `dst` is written last, after the store: it can be the object or the key
                // (`i = a[i]++`, `o = o.x++`).
                Some(d) => {
                    self.emit(enc_abc(Op::ToNumeric, t as u32, t as u32, 0));
                    let n = self.alloc(1, u.span)?;
                    self.incr(op, n, t);
                    self.place_set(obj, &key, n)?;
                    self.mov(d, t);
                }
                None => {
                    self.incr(op, t, t);
                    self.place_set(obj, &key, t)?;
                    if let Some(d) = dst {
                        self.mov(d, t);
                    }
                }
            }
            self.release(m);
            return Ok(());
        }
        let Expr::Ident(id) = unparen(&u.arg) else {
            return Err(self.err(u.span, "update target is not supported yet"));
        };
        let name = id.sym.as_str();
        self.check_use(name, id.span)?;
        self.check_assign(name, id.span)?;
        if self.in_tdz(name) {
            return self.tdz_target(name, id.span, dst);
        }
        let ty = self.var_ty(name);
        let m = self.mark();
        let loc = self.resolve(name);
        // An i32's step is the checked instruction whether the counter proof reached it or not
        // (`incr_ty`): one that overflows is a RangeError at the step.
        match loc {
            Some(Resolved::Reg(r)) => match old {
                // `x = x++` leaves `x` as it was, converted.
                Some(d) if d == r => {
                    if ty == Ty::Dyn {
                        self.emit(enc_abc(Op::ToNumeric, r as u32, r as u32, 0));
                    }
                }
                // `d` is written first: the step reads only `d` and `r` (a different register),
                // so nothing sees it early.
                Some(d) => {
                    if ty == Ty::Dyn {
                        self.emit(enc_abc(Op::ToNumeric, d as u32, r as u32, 0));
                        self.incr(op, r, d);
                    } else {
                        self.mov(d, r);
                        self.incr_ty(op, r, r, ty, u.span)?;
                    }
                }
                None => {
                    self.incr_ty(op, r, r, ty, u.span)?;
                    if let Some(d) = dst {
                        self.mov(d, r);
                    }
                }
            },
            Some(loc) => {
                let t = self.alloc(1, u.span)?;
                self.load_var(t, loc)?;
                match old {
                    Some(d) => {
                        if ty == Ty::Dyn {
                            self.emit(enc_abc(Op::ToNumeric, t as u32, t as u32, 0));
                        }
                        let n = self.alloc(1, u.span)?;
                        self.incr_ty(op, n, t, ty, u.span)?;
                        self.store_var(loc, n)?;
                        self.mov(d, t);
                    }
                    None => {
                        self.incr_ty(op, t, t, ty, u.span)?;
                        self.store_var(loc, t)?;
                        if let Some(d) = dst {
                            self.mov(d, t);
                        }
                    }
                }
            }
            None => return Err(self.err(u.span, &format!("`{}` is not defined", id.sym))),
        }
        self.release(m);
        Ok(())
    }
}
