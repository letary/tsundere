//! Converting reads (docs/language.md, "Inference"): the guarded reads of a value that flows into an
//! inferred variable (`infer`). Such a read converts on a miss, as a gate written around it would:
//! the read as written, then `+x` (`ToF64`), and execution goes on in typed code. Nothing restarts
//! and no untyped copy of the tree is needed, so typed code spans statements.
//!
//! - **What a read is read as** (`conv_read_ty`): a typed field, a dense array's or a typed
//!   array's element as a double (an `i32` field widened: a miss gives `+x`, which keeps what
//!   arithmetic does with `undefined`, where `x | 0` would not), a dense array's `length` as an
//!   int32 (every array, typed array and string has an int32 length, so a miss converts nothing a
//!   legal program holds).
//! - **The instructions**: an element is `GetNumF` (`+a[i]` whatever `a` is, one instruction with
//!   its own slow path), and so is a field read alone, `p.x`: `GetFieldNF` / `GetFieldNW` (`+p.x`,
//!   its slow path the read as written and the conversion). A field read with a default or through a
//!   helper is `GetFieldF` / `GetFieldW`, a `length` `GetLenW`, each with a *stub*: the read as
//!   written (`p.x ?? e`, a field helper's call on the receiver already read), the conversion into
//!   the read's register, and a jump back after the read. The receiver is read once, as written (a
//!   getter on it runs once), before the guard.
//! - **Where a stub lies** (`flush_stubs`): its code is compiled where the read is (its names
//!   resolve there) into a buffer of its own (`side_code`) and placed after the statement the read
//!   is in, behind a jump over all of the statement's stubs. So a stub is inside the same `try`
//!   ranges as its read, and the hot path keeps one jump per statement, as a region's has.
//! - **Calls whose result is a number** (`numeric_call`): `Math.f(...)` of the realm's `Math` (its
//!   functions return numbers), and a method of a predicted instance declared to return `f64` /
//!   `i32` (its class's method returns its type; another object's, by TypeScript, a number): the
//!   call as written, then `ToF64` (`ToI32` for `Math.imul` / `Math.clz32`), so the value is typed.
//!   A call of a `Math` function the interpreter computes itself (`MathF`'s) is `MathNF` before
//!   those two, which gives the double and jumps over them (`expr::math_num`).
//! - **Comparisons**: `i < a.length` of a predicted array compares int32s, the `length` a converting
//!   read (`cond::compare`). Any other comparison, and every test, is compiled as written.

use swc_common::{BytePos, Span, Spanned};
use swc_ecma_ast::*;
use tsundere_core::build::intern;
use tsundere_core::opcode::{Op, enc_abc};

use super::expr::unparen;
use super::scope::Kind;
use super::structs::Pred;
use super::typed::Ty;
use super::{Compiler, Patch, R};

/// The code a converting read runs on a miss (see the module comment): placed after its statement.
pub(super) struct Stub {
    pub(super) code: Vec<u32>,
    /// The read's miss, patched to the stub's place.
    pub(super) miss: Patch,
    /// Where the stub goes back to: after the read (and its widening).
    pub(super) back: usize,
}

/// The `Math` functions whose result is a number, and those whose result is an int32.
const MATH_I32: &[&str] = &["imul", "clz32"];
const MATH_F64: &[&str] = &[
    "abs", "acos", "acosh", "asin", "asinh", "atan", "atan2", "atanh", "cbrt", "ceil", "cos", "cosh", "exp", "expm1", "floor", "fround", "hypot", "log", "log10", "log1p",
    "log2", "max", "min", "pow", "random", "round", "sign", "sin", "sinh", "sqrt", "tan", "tanh", "trunc",
];

impl Compiler {
    /// Whether a converting tree may start here: not inside one, and not in a generator or an async
    /// function, whose `yield` / `await` a stub placed after its statement could hold.
    pub(super) fn may_convert(&self) -> bool {
        let f = self.fns.last().unwrap();
        !self.conv_view && !f.generator && !f.asynk
    }

    /// The kind a guarded read `e` is read as in a converting tree (see the module comment).
    pub(super) fn conv_read_ty(&self, e: &Expr) -> Option<Ty> {
        if self.guard_of(e).is_some() || self.num_read(e) {
            return Some(Ty::F64);
        }
        self.elem_of(e).map(|g| if g.index.is_none() { Ty::I32 } else { Ty::F64 })
    }

    /// Whether `e` is a lone read that converts on a miss what a legal program can hold there (a
    /// field or an element: `undefined` from a hole, a property a tuple lacks), not a `length`.
    pub(super) fn converting_read(&self, e: &Expr) -> bool {
        self.guard_of(e).is_some() || self.num_read(e) || self.elem_of(e).is_some_and(|g| g.index.is_some())
    }

    /// Whether `e` reads a number by its declaration (`Hint::Number`): a property (`num_prop`), a
    /// variable or a parameter declared `number`, a call of a function or a method declared to
    /// return one. The value as written, then `+x`, in a converting tree only.
    pub(super) fn num_read(&self, e: &Expr) -> bool {
        match unparen(e) {
            Expr::Member(_) => self.num_prop(e),
            Expr::Ident(id) => self.var_ty(id.sym.as_str()) == Ty::Dyn && self.pred_of(e) == Pred::Num,
            Expr::Call(c) => c.args.iter().all(|a| a.spread.is_none()) && self.pred_of(e) == Pred::Num,
            _ => false,
        }
    }

    /// Whether `e` reads a property declared a number (`Hint::Number`: `number` on a property of an
    /// object type or on a field of an ordinary class) off an object predicted to be of that type:
    /// `this.hp`, `hit.amount`. No shape says what the property holds, so the read is `+x` of the
    /// read as written (`GetPropN`), in a converting tree only: arithmetic converts its operand
    /// anyway, and a variable such a read starts is typed only where no use can tell `x` from `+x`
    /// (`infer`).
    pub(super) fn num_prop(&self, e: &Expr) -> bool {
        let Expr::Member(m) = unparen(e) else { return false };
        let MemberProp::Ident(f) = &m.prop else { return false };
        let Pred::Obj(i) = self.pred_of(&m.obj) else { return false };
        let o = &self.structs.objs[i];
        // A getter declared to return a number type is read the same: what it returns is that
        // number, and `+x` of it is `x` (`get slip(): f64`, read as `wheel.slip`).
        o.nums.contains(f.sym.as_str()) || o.getters.get(f.sym.as_str()).is_some_and(|at| self.structs.method_results.get(at).is_some_and(|t| *t != Ty::Dyn))
    }

    /// Whether a leaf of the arithmetic `e` is a call of a method declared to return a number
    /// type, on a predicted instance (`numeric_call`'s last case): `wheel.grip() * 2`.
    fn has_method_num(&self, e: &Expr) -> bool {
        match unparen(e) {
            Expr::Bin(b) => self.has_method_num(&b.left) || self.has_method_num(&b.right),
            Expr::Unary(u) => self.has_method_num(&u.arg),
            Expr::Call(c) => {
                let Callee::Expr(callee) = &c.callee else { return false };
                let Expr::Member(m) = unparen(callee) else { return false };
                let MemberProp::Ident(f) = &m.prop else { return false };
                !c.args.iter().any(|a| a.spread.is_some())
                    && self.method_of(&m.obj, f.sym.as_str()).is_some_and(|at| self.structs.method_results.get(&at).is_some_and(|t| *t != Ty::Dyn))
            }
            _ => false,
        }
    }

    /// Whether `e`, whose value goes to no typed place, is arithmetic that reads a number by its
    /// declaration (a property declared one, `num_prop`; a typed field of a predicted instance,
    /// `guard_of`) and is typed once its reads convert: compiled as a converting tree.
    /// Its operands are numbers by their declarations, and arithmetic converts each anyway, so the
    /// tree computes what the text does; without it such code (`this.x + this.vx * dt`) would stay
    /// generic, a read at a time, and a class's (`new Mat4(b.m0 * a.m0 + ..., ...)`) would be a
    /// region: typed code and a copy of each expression as written for the guards' misses, where
    /// a converting read's miss is the instruction's own slow path. What differs from the text is
    /// what the declarations rule out (docs/language.md, "Number hints"): an object that passes
    /// for the instance with a string or a BigInt in a number field (`+` adds where it would join).
    /// Not in the copy of a region that is the code as written.
    pub(super) fn num_tree(&mut self, e: &Expr) -> bool {
        if self.conv_view || self.spec.is_some() || self.no_spec || !self.may_convert() {
            return false;
        }
        let arith = match unparen(e) {
            Expr::Bin(b) => matches!(b.op, BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod),
            Expr::Unary(u) => u.op == UnaryOp::Minus,
            _ => false,
        };
        if !arith || !(self.has_num_prop(e) || self.has_field_read(e) || self.has_method_num(e)) {
            return false;
        }
        self.conv_view = true;
        let typed = self.ety(e) != super::typed::ETy::Dyn;
        self.conv_view = false;
        typed
    }

    /// Whether `b` is a relational comparison (`<`, `<=`, `>`, `>=`) that reads a property declared
    /// a number and is typed once its reads convert: compared as doubles in a converting tree.
    /// Such a comparison converts its operands to numbers anyway (`undefined` is NaN and compares
    /// false either way), unless both are strings, which a declaration of numbers rules out (the
    /// hint's deviation: docs/language.md, "Number hints"). Not an equality: `x === y` converts
    /// nothing, and two `undefined` are equal where two NaN are not.
    pub(super) fn num_compare(&mut self, b: &BinExpr) -> bool {
        if self.conv_view || self.spec.is_some() || self.no_spec || !self.infers() || !self.may_convert() {
            return false;
        }
        if !matches!(b.op, BinaryOp::Lt | BinaryOp::LtEq | BinaryOp::Gt | BinaryOp::GtEq) || !(self.has_num_prop(&b.left) || self.has_num_prop(&b.right)) {
            return false;
        }
        self.conv_view = true;
        let typed = self.ety(&b.left) != super::typed::ETy::Dyn && self.ety(&b.right) != super::typed::ETy::Dyn;
        self.conv_view = false;
        typed
    }

    /// Whether a leaf of the arithmetic `e` is a guarded read of a predicted typed field.
    fn has_field_read(&self, e: &Expr) -> bool {
        if self.guard_of(e).is_some() {
            return true;
        }
        match unparen(e) {
            Expr::Bin(b) => self.has_field_read(&b.left) || self.has_field_read(&b.right),
            Expr::Unary(u) => self.has_field_read(&u.arg),
            _ => false,
        }
    }

    pub(super) fn has_num_prop(&self, e: &Expr) -> bool {
        match unparen(e) {
            Expr::Bin(b) => self.has_num_prop(&b.left) || self.has_num_prop(&b.right),
            Expr::Unary(u) => self.has_num_prop(&u.arg),
            e => self.num_prop(e),
        }
    }

    /// The type of the result of `e` when it is a call whose result is a number (see the module
    /// comment).
    pub(super) fn numeric_call(&self, e: &Expr) -> Option<Ty> {
        let Expr::Call(c) = unparen(e) else { return None };
        let Callee::Expr(callee) = &c.callee else { return None };
        let Expr::Member(m) = unparen(callee) else { return None };
        let MemberProp::Ident(f) = &m.prop else { return None };
        if c.args.iter().any(|a| a.spread.is_some()) {
            return None;
        }
        let name = f.sym.as_str();
        if let Expr::Ident(o) = unparen(&m.obj)
            && o.sym == "Math"
            && matches!(self.find("Math"), Some((l, _)) if l.kind == Kind::Global)
        {
            return if MATH_I32.contains(&name) {
                Some(Ty::I32)
            } else if MATH_F64.contains(&name) {
                Some(Ty::F64)
            } else {
                None
            };
        }
        // `s.charCodeAt(i)` of a place declared a string: a unit, or NaN past the end.
        if name == "charCodeAt" && c.args.len() == 1 && self.pred_of(&m.obj) == Pred::Str {
            return Some(Ty::F64);
        }
        // A method declared to return a number type, on a predicted instance: read as a double.
        let at = self.method_of(&m.obj, name)?;
        self.structs.method_results.get(&at).filter(|t| **t != Ty::Dyn).map(|_| Ty::F64)
    }

    /// Where the function of the method `name` of what `obj` is predicted to be starts.
    fn method_of(&self, obj: &Expr, name: &str) -> Option<BytePos> {
        match self.pred_of(obj) {
            Pred::Obj(i) => self.structs.objs[i].methods.get(name).copied(),
            // The class itself: a static method (`Vec3.dot(a, b)`).
            Pred::ObjClass(i) => self.structs.objs[i].statics.get(name).copied(),
            _ => None,
        }
    }

    /// `dst = e` for a converting read or a numeric call in a converting tree (`conv_view`):
    /// `false` when `e` is neither.
    pub(super) fn conv_expr(&mut self, e: &Expr, dst: usize) -> R<bool> {
        if let Some(g) = self.guard_of(e) {
            let (recv, slot, field, kind, folded, synthetic) = (g.recv, g.slot, g.field.clone(), g.kind, g.folded, g.synthetic);
            self.conv_field(e, recv, slot, &field, kind, dst)?;
            self.structs.reads += 1;
            self.structs.conv_reads += 1;
            self.structs.folded += folded as usize;
            self.structs.synthetic += synthetic as usize;
            return Ok(true);
        }
        if let Some(g) = self.elem_of(e) {
            let (recv, index) = (g.recv, g.index);
            self.conv_elem(recv, index, dst, e.span())?;
            self.structs.elem_reads += 1;
            self.structs.conv_reads += 1;
            return Ok(true);
        }
        if self.num_read(e) {
            self.num_read_to(e, dst)?;
            self.structs.conv_reads += 1;
            return Ok(true);
        }
        if let Some(t) = self.numeric_call(e) {
            // A function of `Math` the interpreter computes itself: one instruction for the
            // call and its conversion (`MathNF`).
            if t == Ty::F64 && self.math_num(e, dst)? {
                return Ok(true);
            }
            self.as_written_then(e, dst, if t == Ty::I32 { Op::ToI32 } else { Op::ToF64 })?;
            return Ok(true);
        }
        Ok(false)
    }

    /// `dst = +e` for a read of a number by its declaration (`num_read`): a property is one
    /// instruction (`GetPropN`: the read as written and the conversion, the receiver read once as
    /// written), a variable in a register is converted from it, a call is the call as written and
    /// then `ToF64`.
    fn num_read_to(&mut self, e: &Expr, dst: usize) -> R<()> {
        match unparen(e) {
            Expr::Member(m) => {
                let MemberProp::Ident(f) = &m.prop else { unreachable!("a number property's read") };
                // A getter's read is the read as written, which a bundler's target makes the
                // getter's body in place (`GuardGetter`), and then the conversion; `GetPropN`
                // would call the getter through the VM at every read.
                if matches!(self.pred_of(&m.obj), Pred::Obj(i) if !self.structs.objs[i].nums.contains(f.sym.as_str())) {
                    return self.as_written_then(e, dst, Op::ToF64);
                }
                let mark = self.mark();
                if self.elem_field(&m.obj, 0, f.sym.as_str(), tsundere_core::interp::ELEM_FIELD_PROP, dst)? {
                    self.release(mark);
                    return Ok(());
                }
                let r = self.conv_recv(&m.obj)?;
                self.emit(enc_abc(Op::GetPropN, dst as u32, r as u32, 0));
                self.emit(intern(f.sym.as_str()));
                self.emit(0);
                self.emit(0);
                self.release(mark);
                Ok(())
            }
            Expr::Ident(id) => match self.resolve(id.sym.as_str()) {
                Some(super::scope::Resolved::Reg(r)) if !self.in_tdz(id.sym.as_str()) => {
                    self.check_use(id.sym.as_str(), id.span)?;
                    self.emit(enc_abc(Op::ToF64, dst as u32, r as u32, 0));
                    Ok(())
                }
                _ => self.as_written_then(e, dst, Op::ToF64),
            },
            _ => self.as_written_then(e, dst, Op::ToF64),
        }
    }

    /// `dst = gate(e)`: `e` as written (its receiver and its arguments are no typed tree), then the
    /// conversion `gate` (`ToF64` / `ToI32`).
    pub(super) fn as_written_then(&mut self, e: &Expr, dst: usize, gate: Op) -> R<()> {
        let m = self.mark();
        let r = self.alloc(1, e.span())?;
        let was = core::mem::replace(&mut self.conv_view, false);
        let done = self.expr_to(e, r);
        self.conv_view = was;
        done?;
        self.emit(enc_abc(gate, dst as u32, r as u32, 0));
        self.release(m);
        Ok(())
    }

    /// The receiver of a converting read, read once as written.
    fn conv_recv(&mut self, recv: &Expr) -> R<usize> {
        let was = core::mem::replace(&mut self.conv_view, false);
        let r = self.expr_any(recv);
        self.conv_view = was;
        r
    }

    /// A field's converting read (`e` is `p.x`, `p.x ?? d` or a helper's call `h(p)`). `p.x` alone
    /// is one instruction (`GetFieldNF` / `GetFieldNW`, whose slow path is the read as written and
    /// `+x`); the others a guarded read and a stub with the code as written.
    fn conv_field(&mut self, e: &Expr, recv: &Expr, slot: usize, field: &str, kind: Ty, dst: usize) -> R<()> {
        let span = e.span();
        let m = self.mark();
        let bits = if kind == Ty::I32 { tsundere_core::interp::ELEM_FIELD_I32 } else { 0 };
        if matches!(unparen(e), Expr::Member(_)) && self.elem_field(recv, slot, field, bits, dst)? {
            self.release(m);
            return Ok(());
        }
        let r = self.conv_recv(recv)?;
        if matches!(unparen(e), Expr::Member(_)) {
            let op = if kind == Ty::I32 { Op::GetFieldNW } else { Op::GetFieldNF };
            self.emit(enc_abc(op, dst as u32, r as u32, slot as u32));
            self.emit(intern(field));
            self.emit(0);
            self.emit(0);
            self.release(m);
            return Ok(());
        }
        let wide = kind == Ty::I32;
        let t = if wide { self.alloc(1, span)? } else { dst };
        let op = if wide { Op::GetFieldW } else { Op::GetFieldF };
        let pos = self.field_op(op, t, r, slot, field);
        if wide {
            self.emit(enc_abc(Op::WToF, dst as u32, t as u32, 0));
        }
        let back = self.here();
        let atom = intern(field);
        let code = self.side_code(|c| {
            let x = c.alloc(1, span)?;
            match unparen(e) {
                // `p.x ?? d`: the property, and `d` where it is nullish.
                Expr::Bin(b) if b.op == BinaryOp::NullishCoalescing => {
                    c.get_prop(x, r, atom);
                    let j = c.emit(enc_abc(Op::JmpNotNil, x as u32, 0, 0));
                    c.emit(0);
                    c.expr_to(&b.right, x)?;
                    let here = c.here();
                    c.patch(Patch::Aux(j), here)?;
                }
                // `h(p)`: the helper called with the receiver already read.
                Expr::Call(call) => {
                    let Callee::Expr(h) = &call.callee else { unreachable!("a helper's call") };
                    let w = c.window(1, None, span)?;
                    c.expr_to(h, w)?;
                    c.mov(w + 4, r);
                    c.emit(enc_abc(Op::Call, w as u32, 1, 0));
                    c.mov(x, w);
                }
                _ => c.get_prop(x, r, atom),
            }
            c.emit(enc_abc(Op::ToF64, dst as u32, x as u32, 0));
            Ok(())
        })?;
        self.f().stubs.push(Stub { code, miss: Patch::Field(pos), back });
        self.release(m);
        Ok(())
    }

    /// `a[i].x` with the receiver `a[i]` an element: the element's read and the field's in one
    /// instruction (`GetElemFN`, `GetElemFNI` for an index up to 127), whose slow path is
    /// `GetElem` and then `GetFieldNF` / `GetFieldNW` / `GetPropN`, by the kind `bits` (0,
    /// `ELEM_FIELD_I32`, `ELEM_FIELD_PROP`). The array, then the key, as `a[i]` reads them.
    /// `false` (nothing emitted) for any other receiver, and for a key that is a string literal or
    /// another constant.
    fn elem_field(&mut self, recv: &Expr, slot: usize, field: &str, bits: u32, dst: usize) -> R<bool> {
        let Expr::Member(mem) = unparen(recv) else { return Ok(false) };
        let MemberProp::Computed(c) = &mem.prop else { return Ok(false) };
        let key = unparen(&c.expr);
        let imm = match self.num_of(key) {
            _ if matches!(key, Expr::Lit(Lit::Str(_))) => return Ok(false),
            Some(n) if (0.0..=127.0).contains(&n) && n.fract() == 0.0 => Some(n as u32),
            Some(_) => return Ok(false),
            None => None,
        };
        let was = core::mem::replace(&mut self.conv_view, false);
        let read = (|| -> R<(Op, usize, u32)> {
            let arr = self.stable(&mem.obj, &[key])?;
            Ok(match imm {
                Some(n) => (Op::GetElemFNI, arr, n),
                None => (Op::GetElemFN, arr, self.key_any(key)? as u32),
            })
        })();
        self.conv_view = was;
        let (op, arr, c) = read?;
        self.emit(enc_abc(op, dst as u32, arr as u32, c));
        self.emit(intern(field));
        self.emit(0);
        self.emit(0);
        self.emit(slot as u32 & 0xff | bits);
        Ok(true)
    }

    /// An element's converting read (`GetNumF`), or a `length`'s (`GetLenW` and a stub).
    fn conv_elem(&mut self, recv: &Expr, index: Option<&Expr>, dst: usize, span: Span) -> R<()> {
        let m = self.mark();
        let r = self.conv_recv(recv)?;
        match index {
            None => {
                let pos = self.emit(enc_abc(Op::GetLenW, dst as u32, r as u32, 0));
                self.emit(0);
                let back = self.here();
                let code = self.side_code(|c| {
                    let x = c.alloc(1, span)?;
                    c.get_prop(x, r, intern("length"));
                    c.emit(enc_abc(Op::ToI32, dst as u32, x as u32, 0));
                    Ok(())
                })?;
                self.f().stubs.push(Stub { code, miss: Patch::Aux(pos), back });
            }
            Some(i) => match self.num_of(i).filter(|n| (0.0..=127.0).contains(n) && n.fract() == 0.0) {
                Some(n) => self.get_num_imm(dst, r, n as usize),
                None => {
                    let ix = self.key_any(i)?;
                    self.emit(enc_abc(Op::GetNumF, dst as u32, r as u32, ix as u32));
                }
            },
        }
        self.release(m);
        Ok(())
    }

    /// `GetNumFI dst r n`; or, when the last instruction is such a read of the element before from
    /// the same array into the register before (or a `GetNumsF` that ends there), that instruction
    /// grown into a `GetNumsF` that reads this element too: `Mat4`'s sixteen reads in one
    /// instruction. Only where nothing may jump between the two (`FnCtx::label`), and while the
    /// registers written are not the array's (`GetNumsF` reads it throughout).
    fn get_num_imm(&mut self, dst: usize, r: usize, n: usize) {
        use tsundere_core::opcode::{a, b, c, op_of};
        let f = self.f();
        let len = f.code.len();
        if dst != r && f.last_num != usize::MAX && f.last_num + 1 == len && f.label < len {
            let w = f.code[len - 1];
            let (start, count) = match op_of(w) {
                Op::GetNumFI => (c(w), 1),
                Op::GetNumsF => (c(w) & 15, (c(w) >> 4) + 1),
                _ => (usize::MAX, 0),
            };
            if b(w) == r && a(w) + count == dst && start + count == n && n <= 15 {
                f.code[len - 1] = enc_abc(Op::GetNumsF, a(w) as u32, r as u32, (start | count << 4) as u32);
                return;
            }
        }
        let pos = self.emit(enc_abc(Op::GetNumFI, dst as u32, r as u32, n as u32));
        self.f().last_num = if dst != r { pos } else { usize::MAX };
    }

    /// Compiles `f` into a buffer of its own, where the code it emits would go (its names resolve
    /// here; its jumps are relative): a stub's code, untyped (no region, no converting read). The
    /// positions it would record are dropped: its statement's position covers it (`flush_stubs`).
    pub(super) fn side_code(&mut self, f: impl FnOnce(&mut Self) -> R<()>) -> R<Vec<u32>> {
        let fc = self.f();
        let saved = core::mem::take(&mut fc.code);
        // The buffer's instructions are placed later: no declared kind is kept for them.
        let hints = fc.hints.len();
        let positions = fc.positions.len();
        let last = fc.positions.last().copied();
        let m = self.mark();
        let (view, no_spec) = (self.conv_view, self.no_spec);
        self.conv_view = false;
        self.no_spec = true;
        let r = f(self);
        self.conv_view = view;
        self.no_spec = no_spec;
        self.release(m);
        let fc = self.f();
        let code = core::mem::replace(&mut fc.code, saved);
        fc.hints.truncate(hints);
        fc.positions.truncate(positions);
        if let (Some(l), Some(p)) = (last, fc.positions.last_mut()) {
            *p = l;
        }
        r.map(|()| code)
    }

    /// Places the stubs the statement that started with `from` stubs pending made (see the module
    /// comment): after its code, behind one jump over them; each stub at the statement's
    /// position `lo`.
    pub(super) fn flush_stubs(&mut self, from: usize, lo: BytePos) -> R<()> {
        if self.f().stubs.len() == from {
            return Ok(());
        }
        let stubs: Vec<Stub> = self.f().stubs.drain(from..).collect();
        let over = self.jmp();
        self.position(lo);
        for s in stubs {
            let at = self.here();
            self.patch(s.miss, at)?;
            self.f().code.extend(s.code);
            let j = self.jmp();
            self.patch(j, s.back)?;
        }
        let end = self.here();
        self.patch(over, end)
    }
}
