//! Conditions and comparisons. `cond` compiles an expression for its truthiness straight to
//! jumps: `!`, `&&` and `||` become control flow, a comparison is one compare-and-jump instruction
//! (against the constant table when one side is a numeric literal). A comparison or `!` used as
//! a value goes through the same jumps (`bool_value`). `typeof x` against a string literal is a
//! test of `x`'s tag (`typeof_test`), with no string made.
//!
//! When both sides of a comparison are typed it uses the unchecked forms (`cmp_float`): in doubles
//! when either side is an `f64` or a literal that is not an int32, else as int32.

use tsundere_core::Value;
use tsundere_core::interp::TYPEOF_NAMES;
use tsundere_core::opcode::{Op, enc_abc, typed};
use swc_ecma_ast::*;

use super::expr::unparen;
use super::typed::{ETy, int_lit};
use super::{Compiler, Patch, R};

/// `typeof x` compared with a string literal, in either order (`===`, `!==`, `==`, `!=`: `typeof`
/// gives a string, so the loose forms are the strict ones): `x`, and the index of the string in
/// `TYPEOF_NAMES`, none for a string `typeof` never gives.
pub(super) fn typeof_cmp(b: &BinExpr) -> Option<(&Expr, Option<u32>)> {
    fn arg(e: &Expr) -> Option<&Expr> {
        match unparen(e) {
            Expr::Unary(u) if u.op == UnaryOp::TypeOf => Some(&*u.arg),
            _ => None,
        }
    }
    let lit = |e: &Expr| match unparen(e) {
        Expr::Lit(Lit::Str(s)) => Some(TYPEOF_NAMES.iter().position(|n| &*s.value == *n).map(|n| n as u32)),
        _ => None,
    };
    match (arg(&b.left), lit(&b.right), arg(&b.right), lit(&b.left)) {
        (Some(x), Some(t), ..) | (.., Some(x), Some(t)) => Some((x, t)),
        _ => None,
    }
}

impl Compiler {
    /// A comparison or `!` used as a value.
    pub(super) fn bool_value(&mut self, e: &Expr, dst: usize) -> R<()> {
        // A temporary, which nothing reads before the expression ends, is written first: false,
        // then true where the condition does not jump.
        if !self.is_local_reg(dst) {
            self.emit(enc_abc(Op::LoadPrim, dst as u32, 2, 0));
            let jf = self.cond(e, false)?;
            self.emit(enc_abc(Op::LoadPrim, dst as u32, 3, 0));
            let here = self.here();
            return self.patch_all(jf, here);
        }
        let jf = self.cond(e, false)?;
        self.emit(enc_abc(Op::LoadPrim, dst as u32, 3, 0));
        let j = self.jmp();
        let here = self.here();
        self.patch_all(jf, here)?;
        self.emit(enc_abc(Op::LoadPrim, dst as u32, 2, 0));
        let here = self.here();
        self.patch(j, here)?;
        Ok(())
    }

    /// Emits jumps taken when the truthiness of `e` equals `when`; falls through otherwise.
    pub(super) fn cond(&mut self, e: &Expr, when: bool) -> R<Vec<Patch>> {
        // A test is no part of a converting tree (`convert`): its comparisons are as written.
        if self.conv_view {
            self.conv_view = false;
            let r = self.cond(e, when);
            self.conv_view = true;
            return r;
        }
        let e = unparen(e);
        // A literal (`true`, `1`, a minifier's `!0`): the jump is taken always or never.
        if let Some(t) = self.const_truthy(e) {
            return Ok(if t == when { vec![self.jmp()] } else { Vec::new() });
        }
        match e {
            Expr::Unary(u) if u.op == UnaryOp::Bang => return self.cond(&u.arg, !when),
            Expr::Bin(b) => match b.op {
                BinaryOp::LogicalAnd | BinaryOp::LogicalOr => {
                    // `a && b` is false as soon as `a` is; `a || b` is true as soon as `a` is.
                    let short = b.op == BinaryOp::LogicalOr;
                    return if when == short {
                        let mut p = self.cond(&b.left, short)?;
                        p.extend(self.cond(&b.right, short)?);
                        Ok(p)
                    } else {
                        let skip = self.cond(&b.left, short)?;
                        let p = self.cond(&b.right, when)?;
                        let here = self.here();
                        self.patch_all(skip, here)?;
                        Ok(p)
                    };
                }
                BinaryOp::Lt | BinaryOp::LtEq | BinaryOp::Gt | BinaryOp::GtEq | BinaryOp::EqEqEq | BinaryOp::NotEqEq => {
                    return self.compare(b, when);
                }
                BinaryOp::EqEq | BinaryOp::NotEq => return self.loose_compare(b, when),
                _ => {}
            },
            _ => {}
        }
        let m = self.mark();
        let r = self.expr_any(e)?;
        let pos = self.emit(enc_abc(if when { Op::JmpIf } else { Op::JmpIfNot }, r as u32, 0, 0));
        self.emit(0);
        self.release(m);
        Ok(vec![Patch::Aux(pos)])
    }

    fn compare(&mut self, b: &BinExpr, when: bool) -> R<Vec<Patch>> {
        use BinaryOp::*;
        // Only the equalities: `typeof x > "u"` (a minifier's `=== "undefined"`) compares the strings.
        if matches!(b.op, EqEqEq | NotEqEq)
            && let Some((x, t)) = typeof_cmp(b)
        {
            return self.typeof_test(x, t, (b.op == EqEqEq) == when);
        }
        // An int32 against a predicted array's `length` (`i < a.length`): an int32 compare, the
        // length a converting read (`convert`: every array, typed array and string has an int32
        // length, so its conversion changes nothing a legal program holds).
        if self.infers() && self.may_convert() && self.length_bound(b) {
            self.conv_view = true;
            let r = self.compare(b, when);
            self.conv_view = false;
            return r;
        }
        // `<`, `<=`, `>`, `>=` of numbers by their declarations (`convert::num_compare`): a
        // converting tree, the reads converted, the compare the doubles'.
        if self.num_compare(b) {
            self.conv_view = true;
            let r = self.compare(b, when);
            self.conv_view = false;
            return r;
        }
        let m = self.mark();
        // Typed operands: the unchecked forms (`None`: dynamic).
        let float = self.cmp_float(b);
        // `===` / `!==` against a string literal, or `true`, `false`, `null`, `undefined` (a
        // minifier's `!0`, `void 0`): the same, against the constant.
        if float.is_none() && matches!(b.op, EqEqEq | NotEqEq) {
            let k8 = |c: &mut Self, e: &Expr| match c.const_prim(e) {
                Some(v) => c.kidx8v(v),
                None => c.str_k8(e),
            };
            let (x, k) = match k8(self, &b.right) {
                Some(k) => (&b.left, Some(k)),
                None => (&b.right, k8(self, &b.left)),
            };
            if let Some(k) = k {
                let x = self.cmp_operand(x, float, None)?;
                let op = if (b.op == EqEqEq) == when { Op::JEqK } else { Op::JNeK };
                let pos = self.emit(enc_abc(op, x as u32, k as u32, 0));
                self.emit(0);
                self.release(m);
                return Ok(vec![Patch::Aux(pos)]);
            }
        }
        // A constant on either side (a module's constant too, `num_value`): one instruction against
        // the constant table.
        let konst = if let Some(n) = self.num_value(&b.right) {
            Some((&b.left, n, b.op))
        } else if let Some(n) = self.num_value(&b.left) {
            let flipped = match b.op {
                Lt => Gt,
                LtEq => GtEq,
                Gt => Lt,
                GtEq => LtEq,
                other => other,
            };
            Some((&b.right, n, flipped))
        } else {
            None
        };
        if let Some((x, (n, v), op)) = konst
            && let Some(k) = match float {
                None => self.kidx8v(v),
                Some(true) => self.kidx8v(Value::number(n)),
                Some(false) => self.kidx8v(Value::int(n as i32)),
            }
        {
            let x = self.cmp_operand(x, float, None)?;
            let op = match (op, when) {
                (Lt, true) => Op::JLtK,
                (Lt, false) => Op::JNLtK,
                (LtEq, true) => Op::JLeK,
                (LtEq, false) => Op::JNLeK,
                (Gt, true) => Op::JGtK,
                (Gt, false) => Op::JNGtK,
                (GtEq, true) => Op::JGeK,
                (GtEq, false) => Op::JNGeK,
                (EqEqEq, true) | (NotEqEq, false) => Op::JEqK,
                _ => Op::JNeK,
            };
            let pos = self.emit(enc_abc(self.cmp_op(op, float), x as u32, k as u32, 0));
            self.emit(0);
            self.release(m);
            return Ok(vec![Patch::Aux(pos)]);
        }
        let l = self.cmp_operand(&b.left, float, Some(&b.right))?;
        let r = self.cmp_operand(&b.right, float, None)?;
        let (op, x, y) = match (b.op, when) {
            (Lt, true) => (Op::JLt, l, r),
            (Lt, false) => (Op::JNLt, l, r),
            (LtEq, true) => (Op::JLe, l, r),
            (LtEq, false) => (Op::JNLe, l, r),
            (Gt, true) => (Op::JLt, r, l),
            (Gt, false) => (Op::JNLt, r, l),
            (GtEq, true) => (Op::JLe, r, l),
            (GtEq, false) => (Op::JNLe, r, l),
            (EqEqEq, true) | (NotEqEq, false) => (Op::JEq, l, r),
            _ => (Op::JNe, l, r),
        };
        // C = 1: the operands are the source's swapped (`a > b` is `b < a`); a conversion of
        // two objects follows the source's order (`numbers::cmp_op`).
        let swapped = float.is_none() && matches!(b.op, Gt | GtEq);
        let pos = self.emit(enc_abc(self.cmp_op(op, float), x as u32, y as u32, swapped as u32));
        self.emit(0);
        self.release(m);
        Ok(vec![Patch::Aux(pos)])
    }

    /// `typeof x` compared with a string literal (`typeof_cmp`): jumps taken when the type is `t`
    /// (`is`), or when it is not. One instruction, which tests the value's tag (`JTypeOf` /
    /// `JNTypeOf`); a string `typeof` never gives (`t` none) is never equal, which folds. The
    /// operand is evaluated either way, as `typeof` evaluates it (a name in its dead zone raises, a
    /// name declared nowhere does not).
    pub(super) fn typeof_test(&mut self, x: &Expr, t: Option<u32>, is: bool) -> R<Vec<Patch>> {
        let m = self.mark();
        let r = self.typeof_operand(x)?;
        let out = match t {
            Some(t) => {
                let pos = self.emit(enc_abc(if is { Op::JTypeOf } else { Op::JNTypeOf }, r as u32, t, 0));
                self.emit(0);
                vec![Patch::Aux(pos)]
            }
            None if is => Vec::new(),
            None => vec![self.jmp()],
        };
        self.release(m);
        Ok(out)
    }

    /// Whether `b` compares an int32 with the `length` of a predicted array (either side).
    fn length_bound(&self, b: &BinExpr) -> bool {
        let int = |c: &Self, e: &Expr| match c.ety(e) {
            ETy::I32 => true,
            ETy::Lit(n) => int_lit(n).is_some(),
            _ => false,
        };
        let len = |c: &Self, e: &Expr| c.elem_of(e).is_some_and(|g| g.index.is_none());
        (len(self, &b.left) && int(self, &b.right)) || (len(self, &b.right) && int(self, &b.left))
    }

    /// `Some(float)` when both sides of a comparison are typed (a literal adapts): compared in
    /// doubles when either side is an f64 or a literal that is not an int32, else as int32.
    fn cmp_float(&self, b: &BinExpr) -> Option<bool> {
        let (lt, rt) = (self.ety(&b.left), self.ety(&b.right));
        let float = |t: ETy| match t {
            ETy::F64 => true,
            ETy::Lit(n) => int_lit(n).is_none(),
            _ => false,
        };
        match (lt, rt) {
            (ETy::Dyn, _) | (_, ETy::Dyn) | (ETy::Lit(_), ETy::Lit(_)) => None,
            _ => Some(float(lt) || float(rt)),
        }
    }

    fn cmp_op(&self, op: Op, float: Option<bool>) -> Op {
        match float {
            Some(f) => typed(op, f).unwrap(),
            None => op,
        }
    }

    /// An operand of a comparison in a register, in the representation `cmp_float` chose.
    fn cmp_operand(&mut self, e: &Expr, float: Option<bool>, then: Option<&Expr>) -> R<usize> {
        let t = self.ety(e);
        match (float, then) {
            (None, Some(then)) => self.operand(e, then),
            (None, None) => self.expr_any(e),
            (Some(true), _) => self.f64_reg(e, t, then),
            (Some(false), _) => self.i32_reg(e, t, then),
        }
    }
}
