//! Spread: `f(...xs, y)`, `new F(...xs)`, `[a, ...xs]`.
//!
//! A call with a spread among its arguments builds them as one array in the first argument slot
//! of its window, `w + 4` (`spread_array`), and calls with `CallSpread` / `NewSpread`, which
//! unpack it in the VM (`tsundere_core::interp::spread`). The array is made in source order: the
//! arguments before the first spread with one `NewArr`, then each later one appended
//! (`ArrPush`) or spread (`ArrSpread`, the VM's iterator: an array, or a string by code point)
//! right after it is evaluated, as JS iterates a spread argument before it evaluates the next one.
//!
//! A typed function is never called with a spread: it trusts its arguments to be exactly its
//! parameters (`stmt`). A hole in an array literal with a spread (`[a, , ...xs, , b]`) is a place
//! deleted once the array is made when it comes before the first spread (as a literal without
//! one has it), and a `length` one longer after it (ArrayAccumulation's elision: the next
//! element goes one index further, a trailing hole sets `length`).

use tsundere_core::build::intern;
use tsundere_core::opcode::{Op, enc_abc};
use swc_common::{Span, Spanned};
use swc_ecma_ast::*;

use super::expr::unparen;
use super::{Compiler, R};

/// Whether a spread is among the arguments.
pub(super) fn has_spread(args: &[ExprOrSpread]) -> bool {
    args.iter().any(|a| a.spread.is_some())
}

/// The argument registers a call window needs: one for the array when there is a spread.
pub(super) fn arg_slots(args: &[ExprOrSpread]) -> usize {
    if has_spread(args) { 1 } else { args.len() }
}

impl Compiler {
    /// The elements into a new array in `dst`, which no named local is (it is written first). A
    /// `None` is a hole (see the module comment).
    pub(super) fn spread_array(&mut self, elems: &[Option<&ExprOrSpread>], dst: usize, span: Span) -> R<()> {
        let m = self.mark();
        let k = elems.iter().position(|e| e.is_some_and(|e| e.spread.is_some())).unwrap_or(elems.len());
        if k > 250 {
            return Err(self.err(span, "more than 250 elements before a spread"));
        }
        let first = self.alloc(k.max(1), span)?;
        for (i, el) in elems[..k].iter().enumerate() {
            match el {
                Some(el) => self.expr_to(&el.expr, first + i)?,
                None => _ = self.emit(enc_abc(Op::LoadPrim, (first + i) as u32, 0, 0)),
            }
        }
        self.emit(enc_abc(Op::NewArr, dst as u32, first as u32, k as u32));
        self.release(m);
        // The holes before the first spread: deleted now, before anything else is appended.
        for (i, el) in elems[..k].iter().enumerate() {
            if el.is_none() {
                let h = self.mark();
                let ix = self.alloc(2, span)?;
                self.load_num(ix, i as f64)?;
                self.emit(enc_abc(Op::DelElem, (ix + 1) as u32, dst as u32, ix as u32));
                self.release(h);
            }
        }
        for el in &elems[k..] {
            let h = self.mark();
            match el {
                Some(el) => {
                    let r = self.expr_any(&el.expr)?;
                    let op = if el.spread.is_some() { Op::ArrSpread } else { Op::ArrPush };
                    self.emit(enc_abc(op, dst as u32, r as u32, 0));
                }
                // A hole after a spread: the array one longer.
                None => {
                    let t = self.alloc(1, span)?;
                    let length = intern("length");
                    self.get_prop(t, dst, length);
                    self.incr(Op::AddI, t, t);
                    self.set_prop(dst, length, t);
                }
            }
            self.release(h);
        }
        Ok(())
    }

    /// An array literal with a spread in it.
    pub(super) fn spread_literal(&mut self, arr: &ArrayLit, dst: usize) -> R<()> {
        let elems: Vec<Option<&ExprOrSpread>> = arr.elems.iter().map(Option::as_ref).collect();
        let m = self.mark();
        let t = if self.is_local_reg(dst) { self.alloc(1, arr.span)? } else { dst };
        self.spread_array(&elems, t, arr.span)?;
        self.mov(dst, t);
        self.release(m);
        Ok(())
    }

    /// The arguments into the window at `w` (allocated with `arg_slots` of them), then the call:
    /// `Call` / `CallM` (`method`: `this` is in `w + 3`), or `CallSpread` with a spread.
    pub(super) fn call_args(&mut self, args: &[ExprOrSpread], w: usize, method: bool, span: Span) -> R<()> {
        if has_spread(args) {
            let elems: Vec<Option<&ExprOrSpread>> = args.iter().map(Some).collect();
            self.spread_array(&elems, w + 4, span)?;
            self.emit(enc_abc(Op::CallSpread, w as u32, method as u32, 0));
        } else {
            for (i, arg) in args.iter().enumerate() {
                self.expr_to(&arg.expr, w + 4 + i)?;
            }
            self.emit(enc_abc(if method { Op::CallM } else { Op::Call }, w as u32, args.len() as u32, 0));
        }
        Ok(())
    }

    /// A call with a spread among its arguments (`expr::call` sends it here).
    pub(super) fn spread_call(&mut self, c: &CallExpr, dst: Option<usize>) -> R<()> {
        let Callee::Expr(callee) = &c.callee else {
            return Err(self.err(c.span, "callee is not supported yet"));
        };
        if let Some((slot, _)) = self.typed_callee(c) {
            // Called as an untyped function when the compile goes on (`table`).
            let blame = self.blame_fn(slot);
            self.type_note(c.span, "a function with typed parameters or result is called with exactly its arguments, without a spread", blame)?;
        }
        let m = self.mark();
        let w = self.window(1, dst, c.span)?;
        let method = match unparen(callee) {
            Expr::Member(mem) => {
                self.expr_to(&mem.obj, w + 3)?;
                self.get_member(w, w + 3, &mem.prop)?;
                true
            }
            // `super.m(...args)`: `this` is the receiver.
            Expr::SuperProp(sp) => {
                self.super_method(sp, w)?;
                true
            }
            other => {
                self.expr_to(other, w)?;
                false
            }
        };
        self.call_args(&c.args, w, method, c.span)?;
        if let Some(d) = dst {
            self.mov(d, w);
        }
        self.release(m);
        Ok(())
    }

    /// `new F(...)` with a spread among its arguments (`expr::new_call` sends it here): the window
    /// of `New` (F the new target in the `this` slot, the register below it for the object made),
    /// the arguments as one array.
    pub(super) fn spread_new(&mut self, e: &NewExpr, dst: usize) -> R<()> {
        let args = e.args.as_deref().unwrap_or(&[]);
        let m = self.mark();
        let save = self.new_save(dst, e.span)?;
        let w = self.window(1, None, e.span)?;
        self.expr_to(&e.callee, w)?;
        self.mov(w + 3, w);
        self.spread_args(args, w, e.span())?;
        self.emit(enc_abc(Op::NewSpread, w as u32, 0, save as u32));
        self.emit(enc_abc(Op::NewEnd, w as u32, 0, save as u32));
        self.mov(dst, save);
        self.release(m);
        Ok(())
    }

    /// The arguments of a call with a spread, as one array in the window's first argument slot.
    pub(super) fn spread_args(&mut self, args: &[ExprOrSpread], w: usize, span: Span) -> R<()> {
        let elems: Vec<Option<&ExprOrSpread>> = args.iter().map(Some).collect();
        self.spread_array(&elems, w + 4, span)
    }
}
