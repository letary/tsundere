//! Guarded writes (a struct's field, an element of a dense or typed array) and the stores that
//! make an array dense.

use super::*;

impl Compiler {
    /// `p.x = e` / `p.x op= e` written to a predicted struct's field, guarded, when the value is a
    /// region of the field's kind (see the module comment). `false`: nothing compiled.
    pub(in crate::compile) fn field_store(&mut self, a: &AssignExpr, op: Option<BinaryOp>, dst: Option<usize>) -> R<bool> {
        if self.spec.is_some() || self.no_spec || self.structs.list.is_empty() {
            return Ok(false);
        }
        let AssignTarget::Simple(SimpleAssignTarget::Member(mem)) = &a.left else { return Ok(false) };
        let MemberProp::Ident(f) = &mem.prop else { return Ok(false) };
        if matches!(unparen(&mem.obj), Expr::This(_)) && !self.pure_recv(&mem.obj) {
            return Ok(false);
        }
        let Some((slot, kind)) = self.field_of(&mem.obj, f.sym.as_str()) else { return Ok(false) };
        let Some((rt, guards, _)) = self.spec_walk(&a.right) else { return Ok(false) };
        let vt = match op {
            None => rt,
            Some(bop) => {
                let bits = !matches!(bop, BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod);
                if bits && (kind == Ty::F64 || rt == ETy::F64) {
                    return Ok(false);
                }
                bin_ty(bop, kind.into(), rt)
            }
        };
        // An f64 into an i32 field: converted as the field converts what is stored (`x | 0`); the
        // value of the assignment, and what a miss of the write writes, stay the f64.
        let narrow = kind == Ty::I32 && matches!(vt, ETy::F64 | ETy::Lit(_)) && !matches!(vt, ETy::Lit(n) if crate::compile::typed::int_lit(n).is_some());
        // Nothing guarded but the write: the generic write's cache (`SetPropNum`) is as fast.
        let fits = matches!((kind, vt), (Ty::F64, ETy::F64 | ETy::I32) | (Ty::I32, ETy::I32)) || narrow;
        if !fits || (op.is_none() && guards == 0) {
            return Ok(false);
        }
        let field = f.sym.to_string();
        let atom = intern(&field);
        self.structs.regions += 1;
        let m = self.mark();
        // The receiver first, once, as JS evaluates it.
        let obj = self.expr_any(&mem.obj)?;
        let v = self.alloc(1, a.span)?;
        let raw = if narrow { self.alloc(1, a.span)? } else { v };
        self.spec = Some(Vec::new());
        let typed = (|| -> R<()> {
            match op {
                None if vt == kind.into() => self.expr_to(&a.right, v)?,
                None => {
                    let r = self.f64_reg(&a.right, vt, None)?;
                    self.mov(raw, r);
                }
                Some(bop) => {
                    let t = self.alloc(1, a.span)?;
                    let read = if kind == Ty::F64 { Op::GetFieldF } else { Op::GetFieldW };
                    let pos = self.field_op(read, t, obj, slot, &field);
                    self.spec.as_mut().unwrap().push(Patch::Field(pos));
                    self.structs.reads += 1;
                    self.typed_op(bop, t, kind.into(), &a.right, rt, raw, a.span)?;
                }
            }
            Ok(())
        })();
        let misses = self.spec.take().unwrap_or_default();
        typed?;
        if narrow {
            self.emit(enc_abc(Op::ToI32, v as u32, raw as u32, 0));
        }
        let write = if kind == Ty::F64 { Op::SetFieldF } else { Op::SetFieldW };
        let set = self.field_op(write, obj, v, slot, &field);
        self.structs.writes += 1;
        if let Some(d) = dst {
            self.mov(d, raw);
        }
        let j = self.jmp();
        // A guard's miss in the value: the assignment as written.
        let here = self.here();
        self.patch_all(misses, here)?;
        self.no_spec = true;
        let written = match op {
            None => self.expr_to(&a.right, raw),
            Some(bop) => {
                self.get_prop(raw, obj, atom);
                self.binary(bop, raw, &a.right, raw, a.span)
            }
        };
        self.no_spec = false;
        written?;
        // The write's miss: the generic write of the same value.
        let here = self.here();
        self.patch(Patch::Field(set), here)?;
        self.set_prop(obj, atom, raw);
        if let Some(d) = dst {
            self.mov(d, raw);
        }
        let end = self.here();
        self.patch(j, end)?;
        self.release(m);
        Ok(true)
    }

    /// `a[i] = e` / `a[i] op= e` written to an element of a predicted dense or typed array,
    /// guarded, when the value is a region or the write an operation on the element. `false`:
    /// nothing compiled.
    pub(in crate::compile) fn elem_store(&mut self, a: &AssignExpr, op: Option<BinaryOp>, dst: Option<usize>) -> R<bool> {
        if self.spec.is_some() || self.no_spec || !self.structs.any() {
            return Ok(false);
        }
        let AssignTarget::Simple(SimpleAssignTarget::Member(mem)) = &a.left else { return Ok(false) };
        let MemberProp::Computed(c) = &mem.prop else { return Ok(false) };
        // The element's kind as written, and the instructions that write it.
        let (kind, typed_array) = match self.pred_of(&mem.obj) {
            Pred::Dense(k, _) => (k, false),
            Pred::Typed(_) => (Ty::F64, true),
            _ => return Ok(false),
        };
        let Some((rt, guards, _)) = self.spec_walk(&a.right) else { return Ok(false) };
        // Nothing guarded in the value: one instruction, with no region and no miss.
        if op.is_none() && guards == 0 {
            return self.elem_store_num(mem, c, &a.right, rt, dst);
        }
        let vt = match op {
            None => rt,
            Some(bop) => {
                let bits = !matches!(bop, BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod);
                if bits && (kind == Ty::F64 || rt == ETy::F64) {
                    return Ok(false);
                }
                bin_ty(bop, kind.into(), rt)
            }
        };
        // What the write takes: a dense array a value of its kind (an `i32` into an `f64[]`
        // widens); a typed array either, converted as its element type converts.
        // An f64 into an `i32[]` is converted as the array converts what is stored (`x | 0`); the
        // value of the assignment, and what a miss of the write writes, stay the f64.
        let narrow = !typed_array && kind == Ty::I32 && (vt == ETy::F64 || matches!(vt, ETy::Lit(n) if crate::compile::typed::int_lit(n).is_none()));
        let wt = match (kind, vt, typed_array) {
            (_, ETy::Dyn, _) => return Ok(false),
            (Ty::I32, _, false) => Ty::I32,
            (_, ETy::I32, true) => Ty::I32,
            (Ty::I32, ETy::Lit(n), true) if crate::compile::typed::int_lit(n).is_some() => Ty::I32,
            _ => Ty::F64,
        };
        self.structs.regions += 1;
        let m = self.mark();
        // The receiver and the index first, once, as JS evaluates them.
        let obj = self.expr_any(&mem.obj)?;
        let ix = if matches!(unparen(&c.expr), Expr::Bin(_)) {
            self.key_any(&c.expr)?
        } else {
            let ix = self.alloc(1, a.span)?;
            self.expr_to(&c.expr, ix)?;
            ix
        };
        let v = self.alloc(1, a.span)?;
        let raw = if narrow { self.alloc(1, a.span)? } else { v };
        self.spec = Some(Vec::new());
        let typed = (|| -> R<()> {
            let value = |c: &mut Self, e: &Expr, t: ETy, dst: usize| -> R<()> {
                if wt == Ty::F64 || narrow {
                    let r = c.f64_reg(e, t, None)?;
                    c.mov(dst, r);
                } else {
                    let r = c.i32_reg(e, t, None)?;
                    c.mov(dst, r);
                }
                Ok(())
            };
            match op {
                None => value(self, &a.right, vt, raw)?,
                Some(bop) => {
                    let t = self.alloc(1, a.span)?;
                    let read = match (typed_array, kind) {
                        (false, Ty::I32) => Op::GetElemW,
                        (false, _) => Op::GetElemF,
                        (true, Ty::I32) => Op::GetTypedW,
                        (true, _) => Op::GetTypedF,
                    };
                    let pos = self.emit(enc_abc(read, t as u32, obj as u32, ix as u32));
                    self.emit(0);
                    self.spec.as_mut().unwrap().push(Patch::Aux(pos));
                    self.structs.elem_reads += 1;
                    let r = self.alloc(1, a.span)?;
                    self.typed_op(bop, t, kind.into(), &a.right, rt, r, a.span)?;
                    // The result of the operation is `vt`; as the write takes it.
                    if wt == Ty::F64 && vt == ETy::I32 {
                        self.emit(enc_abc(Op::WToF, v as u32, r as u32, 0));
                    } else {
                        self.mov(raw, r);
                    }
                }
            }
            Ok(())
        })();
        let misses = self.spec.take().unwrap_or_default();
        typed?;
        if narrow {
            self.emit(enc_abc(Op::ToI32, v as u32, raw as u32, 0));
        }
        let write = match (typed_array, wt) {
            (false, Ty::I32) => Op::SetElemW,
            (false, _) => Op::SetElemF,
            (true, Ty::I32) => Op::SetTypedW,
            (true, _) => Op::SetTypedF,
        };
        let set = self.emit(enc_abc(write, obj as u32, ix as u32, v as u32));
        self.emit(0);
        self.structs.elem_writes += 1;
        if let Some(d) = dst {
            self.mov(d, raw);
        }
        let j = self.jmp();
        // A guard's miss in the value: the assignment as written.
        let here = self.here();
        self.patch_all(misses, here)?;
        self.no_spec = true;
        let written = match op {
            None => self.expr_to(&a.right, raw),
            Some(bop) => {
                self.emit(enc_abc(Op::GetElem, raw as u32, obj as u32, ix as u32));
                self.binary(bop, raw, &a.right, raw, a.span)
            }
        };
        self.no_spec = false;
        written?;
        // The write's miss: the generic write of the same value.
        let here = self.here();
        self.patch(Patch::Aux(set), here)?;
        self.emit(enc_abc(Op::SetElem, obj as u32, ix as u32, raw as u32));
        if let Some(d) = dst {
            self.mov(d, raw);
        }
        let end = self.here();
        self.patch(j, end)?;
        self.release(m);
        Ok(true)
    }

    /// `a[i] = e` where `e` is typed with nothing guarded in it (a typed local, a literal,
    /// arithmetic on them) and `a` a predicted dense or typed array: `e` computed typed and
    /// written by one instruction, `SetNumF` / `SetNumW` (`interp/elements.rs`), whose slow path is
    /// the generic write of the same value, so neither a region nor a miss: an `f64` into an
    /// `i32[]` is converted as the array converts what is stored, the assignment's value stays the
    /// `f64`. The receiver and the index first, once, as JS evaluates them. `false`: nothing
    /// compiled (the value is dynamic).
    pub(super) fn elem_store_num(&mut self, mem: &MemberExpr, c: &ComputedPropName, value: &Expr, vt: ETy, dst: Option<usize>) -> R<bool> {
        let int = match vt {
            ETy::I32 => true,
            ETy::Lit(n) => crate::compile::typed::int_lit(n).is_some(),
            ETy::F64 => false,
            ETy::Dyn => return Ok(false),
        };
        let m = self.mark();
        let obj = self.expr_any(&mem.obj)?;
        // The value assigns nothing (a typed tree): a variable's own register is the index.
        let ix = self.key_any(&c.expr)?;
        let v = if int { self.i32_reg(value, vt, None)? } else { self.f64_reg(value, vt, None)? };
        self.emit(enc_abc(if int { Op::SetNumW } else { Op::SetNumF }, obj as u32, ix as u32, v as u32));
        self.structs.elem_writes += 1;
        if let Some(d) = dst {
            self.mov(d, v);
        }
        self.release(m);
        Ok(true)
    }

    // -----------------------------------------------------------------------------------------
    // Dense stores

    /// The kind the binding `name` (seen from here) makes the arrays stored into it: a variable
    /// declared `f64[]` / `i32[]`.
    pub(in crate::compile) fn dense_var(&self, name: &str) -> Option<Ty> {
        match self.find(name)?.0.pred {
            Pred::Dense(k, true) => Some(k),
            _ => None,
        }
    }

    /// The kind the property `f` of what `obj` is predicted to be makes the arrays stored into it:
    /// a class's field declared `f64[]` / `i32[]`.
    pub(in crate::compile) fn dense_member(&self, obj: &Expr, f: &str) -> Option<Ty> {
        let p = match self.pred_of(obj) {
            Pred::Obj(i) => self.structs.objs[i].fields.iter().find(|(n, _)| n == f)?.1,
            Pred::Inst(s) => *self.structs.list[s].refs.get(f)?,
            _ => return None,
        };
        match p {
            Pred::Dense(k, _) => Some(k),
            _ => None,
        }
    }

    /// The kind the function being compiled makes the arrays it returns: a result declared
    /// `f64[]` / `i32[]`.
    pub(in crate::compile) fn dense_result(&self) -> Option<Ty> {
        let f = self.fns.last()?;
        if f.synthetic || f.is_main() {
            return None;
        }
        match self.structs.results.get(&f.span.lo)? {
            Pred::Dense(k, _) => Some(*k),
            _ => None,
        }
    }

    /// `ToDense r k`: the array in R[r] made dense of kind `k`, in place (`kind`: none, nothing).
    pub(in crate::compile) fn dense_store(&mut self, r: usize, kind: Option<Ty>) {
        if let Some(k) = kind {
            self.emit(enc_abc(Op::ToDense, r as u32, (k == Ty::I32) as u32, 0));
            self.structs.dense_stores += 1;
        }
    }
}
