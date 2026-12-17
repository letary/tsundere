//! Regions: a tree of typed operations whose leaves are guarded reads, compiled typed and as
//! written, and the guarded reads themselves.

use super::*;

impl Compiler {
    /// The guards a region needs to read the receiver `e` (one per member receiver on its path).
    pub(super) fn recv_guards(&self, e: &Expr) -> usize {
        match self.member_recv(e) {
            Some(MemberRecv::Field(o, _) | MemberRecv::Helper(o, _)) => 1 + self.recv_guards(o),
            Some(MemberRecv::Elem(o, i)) => 1 + self.recv_guards(o) + self.spec_walk(i).map_or(0, |(_, g, _)| g),
            None => 0,
        }
    }

    /// The type of `e` as a region (see the module comment), with how many guards it has and
    /// whether one of them replaces more than a read (a helper's call, a `??`): `None` for what
    /// cannot be in one.
    pub(super) fn spec_walk(&self, e: &Expr) -> Option<(ETy, usize, bool)> {
        if let Some(g) = self.guard_of(e) {
            return Some((g.kind.into(), 1 + self.recv_guards(g.recv), g.folded));
        }
        if let Some(g) = self.elem_of(e) {
            let ix = g.index.and_then(|i| self.spec_walk(i)).map_or(0, |(_, g, _)| g);
            return Some((g.kind.into(), 1 + ix + self.recv_guards(g.recv), false));
        }
        if let Some(n) = self.num_of(e) {
            return Some((ETy::Lit(n), 0, false));
        }
        use BinaryOp::*;
        match unparen(e) {
            Expr::Ident(id) => match self.var_ty(id.sym.as_str()) {
                Ty::Dyn => None,
                t => Some((t.into(), 0, false)),
            },
            Expr::Bin(b) if matches!(b.op, Add | Sub | Mul | Div | Mod | BitAnd | BitOr | BitXor | LShift | RShift | ZeroFillRShift) => {
                let (lt, lg, _) = self.spec_walk(&b.left)?;
                let (rt, rg, _) = self.spec_walk(&b.right)?;
                let bits = !matches!(b.op, Add | Sub | Mul | Div | Mod);
                // A bitwise operator takes int32s (`typed`): an f64 operand needs a gate.
                if bits && (lt == ETy::F64 || rt == ETy::F64) {
                    return None;
                }
                match self.bin_type(b, lt, rt) {
                    ETy::Dyn => None,
                    t => Some((t, lg + rg, true)),
                }
            }
            Expr::Unary(u) if u.op == UnaryOp::Minus => match self.spec_walk(&u.arg)? {
                (ETy::Lit(n), g, f) => Some((ETy::Lit(-n), g, f)),
                (_, g, _) => Some((ETy::F64, g, true)),
            },
            Expr::Unary(u) if u.op == UnaryOp::Tilde => match self.spec_walk(&u.arg)? {
                (ETy::I32, g, _) => Some((ETy::I32, g, true)),
                _ => None,
            },
            Expr::Call(_) if let Some(g) = self.spec_math(e) => Some((ETy::F64, g, true)),
            Expr::Call(c) => {
                let t = self.gate(c)?;
                let (_, g, f) = self.spec_walk(&c.args[0].expr)?;
                Some((t.into(), g, f || g > 0))
            }
            _ => None,
        }
    }

    /// The type `e` is compiled as a region with, when it is one worth it: typed, with a guard,
    /// and more than a lone field read (which the property cache serves as fast) or a read that
    /// replaces a call or a `??`.
    pub(in crate::compile) fn region_ty(&self, e: &Expr) -> Option<Ty> {
        if self.spec.is_some() || self.no_spec || self.conv_view || !self.structs.any() {
            return None;
        }
        // A gate of an element alone is one instruction (`typed::gate_call`).
        if let Expr::Call(c) = unparen(e)
            && self.gate(c).is_some()
            && matches!(unparen(&c.args[0].expr), Expr::Member(m) if matches!(m.prop, MemberProp::Computed(_)))
        {
            return None;
        }
        match self.spec_walk(e)? {
            (ETy::F64, g, true) if g > 0 => Some(Ty::F64),
            (ETy::I32, g, true) if g > 0 => Some(Ty::I32),
            _ => None,
        }
    }

    /// Whether a region whose value leaves it as a value (no gate converts it) is worth its jump
    /// over the code as written: it replaces a helper's call or a `??` (a fold), or it computes a
    /// typed operation. A lone guarded read is not (the cached property read serves it as fast).
    /// One operation was left as written once, when the interpreter ran it about as fast either
    /// way; compiled code runs it typed much faster (`new Vec3(this.x + o.x, ...)`: its reads and
    /// its sum in machine registers instead of three values written to the frame), and the
    /// interpreter runs it no slower (x64, instructions: bench/typed/vecmath.ts 5.60 -> 5.53
    /// billion interpreted, 3.85 -> 3.34 compiled; nbody 7.09 -> 7.00, 4.71 -> 4.02).
    pub(in crate::compile) fn region_worth(&self, e: &Expr) -> bool {
        let (ops, folded) = self.region_ops(e);
        folded || ops >= 1
    }

    /// The typed operations of a region's tree, and whether a guard of it folds a call or a `??`.
    pub(super) fn region_ops(&self, e: &Expr) -> (usize, bool) {
        if let Some(g) = self.guard_of(e) {
            return (0, g.folded);
        }
        if self.elem_of(e).is_some() {
            return (0, false);
        }
        match unparen(e) {
            Expr::Bin(b) => {
                let (l, lf) = self.region_ops(&b.left);
                let (r, rf) = self.region_ops(&b.right);
                (l + r + 1, lf || rf)
            }
            Expr::Unary(u) => {
                let (n, f) = self.region_ops(&u.arg);
                (n + 1, f)
            }
            Expr::Call(c) if self.gate(c).is_some() => self.region_ops(&c.args[0].expr),
            Expr::Call(c) if self.spec_math(e).is_some() => c.args.iter().map(|a| self.region_ops(&a.expr)).fold((1, false), |(n, f), (m, g)| (n + m, f || g)),
            _ => (0, false),
        }
    }

    /// The guards of `e` when it is a call of a function of the realm's `Math` that `MathNF`
    /// computes (`expr::math_call`: each a pure function of numbers) whose arguments are regions:
    /// an operation of a region. Its typed code is `MathNF`, whose miss (`Math` or the function
    /// replaced) is a guard's: the region as written, which calls what the program put there, once.
    pub(in crate::compile) fn spec_math(&self, e: &Expr) -> Option<usize> {
        let Expr::Call(c) = unparen(e) else { return None };
        let Callee::Expr(callee) = &c.callee else { return None };
        if c.args.iter().any(|a| a.spread.is_some()) || self.numeric_call(e) != Some(Ty::F64) {
            return None;
        }
        self.math_call(callee, c.args.len())?;
        c.args.iter().try_fold(0, |g, a| match self.spec_walk(&a.expr)? {
            (ETy::Dyn, _, _) => None,
            (_, n, _) => Some(g + n),
        })
    }

    /// `dst = e` in a region's typed code, `e` a `spec_math` call: its arguments typed into a call
    /// window, then `MathNF`, whose miss jumps to the code as written.
    pub(in crate::compile) fn spec_math_to(&mut self, e: &Expr, dst: usize) -> R<()> {
        let Expr::Call(c) = unparen(e) else { unreachable!("a Math call") };
        let Callee::Expr(callee) = &c.callee else { unreachable!("a Math call") };
        let n = c.args.len();
        let (f, _) = self.math_call(callee, n).expect("a Math call");
        let m = self.mark();
        let w = self.window(n, None, c.span)?;
        for (i, arg) in c.args.iter().enumerate() {
            self.expr_to(&arg.expr, w + 4 + i)?;
        }
        let hit = self.emit(enc_abc(Op::MathNF, dst as u32, (w + 4) as u32, f as u32));
        self.emit(0);
        let miss = self.jmp();
        self.spec.as_mut().expect("a region's typed code").push(miss);
        let here = self.here();
        self.patch(Patch::Aux(hit), here)?;
        self.release(m);
        Ok(())
    }

    /// `dst = e`, a region of type `t` (`region_ty`): its typed code, every guard's miss to the
    /// code as written. `want`: `Dyn` leaves the value as it is on each path (a value); `F64` /
    /// `I32` a gate's: the typed path converts as typed code does, the miss with the gate.
    pub(in crate::compile) fn region(&mut self, e: &Expr, dst: usize, want: Ty, t: Ty) -> R<()> {
        self.structs.regions += 1;
        let m = self.mark();
        self.spec = Some(Vec::new());
        // Straight into `dst` (written last, as `expr_to` writes) unless converted.
        let typed = match (want, t) {
            (Ty::F64, Ty::I32) => self.i32_reg(e, ETy::I32, None).map(|r| _ = self.emit(enc_abc(Op::WToF, dst as u32, r as u32, 0))),
            (Ty::I32, Ty::F64) => self.f64_reg(e, ETy::F64, None).map(|r| _ = self.emit(enc_abc(Op::ToI32, dst as u32, r as u32, 0))),
            _ => self.expr_to(e, dst),
        };
        let misses = self.spec.take().unwrap_or_default();
        typed?;
        let j = self.jmp();
        let here = self.here();
        self.patch_all(misses, here)?;
        self.no_spec = true;
        let written = match want {
            Ty::Dyn => self.expr_to(e, dst),
            _ => self.expr_any(e).map(|x| {
                let gate = if want == Ty::F64 { Op::ToF64 } else { Op::ToI32 };
                self.emit(enc_abc(gate, dst as u32, x as u32, 0));
            }),
        };
        self.no_spec = false;
        written?;
        let end = self.here();
        self.patch(j, end)?;
        self.release(m);
        Ok(())
    }

    /// Notes a read the bundler made of a predicted typed field that is compiled as a property
    /// read: alone in untyped code (`TableReport::synthetic_property_reads`).
    pub(in crate::compile) fn note_lone_read(&mut self, e: &Expr) {
        if !self.no_spec && self.any_fields() && self.guard_of(e).is_some_and(|g| g.synthetic) {
            self.structs.synthetic_lone += 1;
        }
    }

    /// The register that holds the receiver `e` in a region's typed code: a pure one's own, or a
    /// member receiver read guarded into a temporary (its miss the region's). The caller owns the
    /// mark.
    pub(super) fn recv_reg(&mut self, e: &Expr) -> R<usize> {
        let Some(r) = self.member_recv(e) else { return self.expr_any(e) };
        let t = self.alloc(1, e.span())?;
        match r {
            MemberRecv::Field(o, f) | MemberRecv::Helper(o, f) => {
                let helper = matches!(self.member_recv(e), Some(MemberRecv::Helper(..)));
                let x = self.recv_reg(o)?;
                // The slot is found and proved at run time, by the instruction's own cache.
                let pos = self.field_op(Op::GetFieldV, t, x, 0, &f);
                self.spec.as_mut().expect("a member receiver in a region").push(Patch::Field(pos));
                if helper {
                    // `h(o)` is `o.f ?? o`: where `o.f` is nullish the helper's `??` decides.
                    let j = self.emit(enc_abc(Op::JmpNil, t as u32, 0, 0));
                    self.emit(0);
                    self.spec.as_mut().unwrap().push(Patch::Aux(j));
                }
            }
            MemberRecv::Elem(o, i) => {
                let x = self.recv_reg(o)?;
                let ix = self.index_reg(i)?;
                let pos = self.emit(enc_abc(Op::GetElemV, t as u32, x as u32, ix as u32));
                self.emit(0);
                self.spec.as_mut().expect("a member receiver in a region").push(Patch::Aux(pos));
            }
        }
        self.structs.member_reads += 1;
        // What it was declared, for the instruction that reads it (`emit`), as `expr_any` gives.
        let hint = self.declared_kind(e);
        self.f().reg_hint[t] = hint;
        Ok(t)
    }

    /// The register holding an index in a region's typed code: a literal loaded, a typed operation
    /// computed, a variable's own. An operation on typed numbers with no guard in it is computed
    /// with the generic instructions (`index_arith`): on numbers they run no code and give the
    /// same number, an int32 where the operands are int32s, which is what an index is. The caller
    /// owns the mark.
    pub(super) fn index_reg(&mut self, i: &Expr) -> R<usize> {
        if let Some((_, v)) = self.num_value(i) {
            let r = self.alloc(1, i.span())?;
            self.load_val(r, v)?;
            return Ok(r);
        }
        self.key_any(i)
    }

    /// The register holding an element's key `e` (the caller owns the mark): `expr_any`, but an
    /// index computed from typed variables and literals with `+`, `-`, `*` is computed with the
    /// generic instructions (`index_arith`): on numbers they run no code and give the same number,
    /// an int32 where it is one, where the typed instructions would widen each int32 to a double
    /// first.
    pub(in crate::compile) fn key_any(&mut self, e: &Expr) -> R<usize> {
        // An int32 the typed instructions compute as one (a sum whose range is proved: `typed`)
        // needs nothing of the generic ones.
        if self.index_arith || !matches!(unparen(e), Expr::Bin(_)) || !self.plain_arith(e) || self.ety(e) == ETy::I32 {
            return self.expr_any(e);
        }
        self.index_arith = true;
        let r = self.expr_any(e);
        self.index_arith = false;
        r
    }

    /// `dst = e`, `+`, `-`, `*` of numbers (`plain_arith`), with the generic instructions: an int32
    /// where the operands are and the result fits, as JS computes it.
    pub(in crate::compile) fn int_arith_to(&mut self, e: &Expr, dst: usize) -> R<()> {
        let was = core::mem::replace(&mut self.index_arith, true);
        let r = self.expr_to(e, dst);
        self.index_arith = was;
        r
    }

    /// `+`, `-`, `*` on number literals and variables that hold numbers (typed, or dynamic but
    /// always a number: `infer::Decided::numeric`), read with no code run.
    pub(in crate::compile) fn plain_arith(&self, e: &Expr) -> bool {
        match unparen(e) {
            Expr::Bin(b) if matches!(b.op, BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul) => self.plain_arith(&b.left) && self.plain_arith(&b.right),
            Expr::Ident(id) => {
                let name = id.sym.as_str();
                (self.var_ty(name) != Ty::Dyn || self.find(name).is_some_and(|(l, _)| l.inf.numeric)) && !self.in_tdz(name)
            }
            Expr::Lit(Lit::Num(_)) => true,
            _ => false,
        }
    }

    /// `dst = ` the guarded read `g` (in a region: its miss joins the region's).
    pub(in crate::compile) fn guard_read(&mut self, g: Guard, dst: usize) -> R<()> {
        let m = self.mark();
        let r = self.recv_reg(g.recv)?;
        let op = if g.kind == Ty::F64 { Op::GetFieldF } else { Op::GetFieldW };
        let pos = self.field_op(op, dst, r, g.slot, &g.field);
        self.spec.as_mut().expect("a guarded read in a region").push(Patch::Field(pos));
        self.structs.reads += 1;
        self.structs.folded += g.folded as usize;
        self.structs.synthetic += g.synthetic as usize;
        self.release(m);
        Ok(())
    }

    /// `dst = ` the guarded element read `g` (in a region: its miss joins the region's).
    pub(in crate::compile) fn elem_read(&mut self, g: ElemGuard, dst: usize) -> R<()> {
        let m = self.mark();
        let r = self.recv_reg(g.recv)?;
        let ix = match g.index {
            Some(i) => self.index_reg(i)?,
            None => 0,
        };
        let pos = self.emit(enc_abc(g.op, dst as u32, r as u32, ix as u32));
        self.emit(0);
        self.spec.as_mut().expect("a guarded read in a region").push(Patch::Aux(pos));
        self.structs.elem_reads += 1;
        self.release(m);
        Ok(())
    }

    /// A field instruction (`interp/fields.rs`): A B C, the field's name, an empty cache, the miss
    /// (patched later). Its place.
    pub(in crate::compile) fn field_op(&mut self, op: Op, a: usize, b: usize, slot: usize, field: &str) -> usize {
        let pos = self.emit(enc_abc(op, a as u32, b as u32, slot as u32));
        self.emit(intern(field));
        self.emit(0);
        self.emit(0);
        self.emit(0);
        pos
    }
}
