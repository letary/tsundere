//! Optional chaining: `a?.b`, `a?.[k]`, `f?.()`, `o.m?.()`, and every link after one of them.
//!
//! The parser makes each link from the first `?.` on an `OptChainExpr`, optional or not, so a
//! chain is a nest of them, outermost last. It compiles from the inside out (`link`), each link
//! into a register of its own; a `?.` tests the value before it (`JmpNil`) and on undefined or
//! null jumps to the end of the whole chain (`nils`), which yields undefined: nothing after the
//! test runs, arguments and keys included. Parentheses end a chain: `(a?.b).c` reads `.c` of
//! undefined, as JS does, and so does a call of one, `(a?.b)()`, which keeps `a` as `this`.
//!
//! A call link is a method call when its callee is a member (a link or not): the object goes into
//! the window's `this` slot and the function is read from it, as `expr::call` does.

use tsundere_core::opcode::{Op, enc_abc};
use swc_ecma_ast::*;

use super::expr::unparen;
use super::spread::arg_slots;
use super::{Compiler, Patch, R};

/// The chain link `e` is, through the non-null assertions that do not end a chain.
fn link_of(e: &Expr) -> Option<&OptChainExpr> {
    match e {
        Expr::OptChain(o) => Some(o),
        Expr::TsNonNull(n) => link_of(&n.expr),
        _ => None,
    }
}

impl Compiler {
    /// A whole chain into `dst`.
    pub(super) fn opt_chain(&mut self, e: &OptChainExpr, dst: usize) -> R<()> {
        let m = self.mark();
        // Written early (by its links): a temporary when `dst` is a named local.
        let t = if self.is_local_reg(dst) { self.alloc(1, e.span)? } else { dst };
        let mut nils = Vec::new();
        self.link(e, t, &mut nils)?;
        self.nil_end(nils, t)?;
        self.mov(dst, t);
        self.release(m);
        Ok(())
    }

    /// A whole chain for its effects only (`a?.b()` as a statement): a `?.` that meets undefined
    /// or null jumps past it, and no value is made.
    pub(super) fn opt_chain_discard(&mut self, e: &OptChainExpr) -> R<()> {
        let m = self.mark();
        let t = self.alloc(1, e.span)?;
        let mut nils = Vec::new();
        self.link(e, t, &mut nils)?;
        let here = self.here();
        self.patch_all(nils, here)?;
        self.release(m);
        Ok(())
    }

    /// Where the `?.` tests jump: `r` becomes undefined there; the chain's own end joins it.
    fn nil_end(&mut self, nils: Vec<Patch>, r: usize) -> R<()> {
        if nils.is_empty() {
            return Ok(());
        }
        let j = self.jmp();
        let here = self.here();
        self.patch_all(nils, here)?;
        self.emit(enc_abc(Op::LoadPrim, r as u32, 0, 0));
        let end = self.here();
        self.patch(j, end)
    }

    fn jmp_nil(&mut self, r: usize) -> Patch {
        let pos = self.emit(enc_abc(Op::JmpNil, r as u32, 0, 0));
        self.emit(0);
        Patch::Aux(pos)
    }

    /// `e` into `r`: through `link` when it is a link of the chain, else as any expression.
    fn chain_into(&mut self, e: &Expr, r: usize, nils: &mut Vec<Patch>) -> R<()> {
        match link_of(e) {
            Some(o) => self.link(o, r, nils),
            None => self.expr_to(e, r),
        }
    }

    /// One link into `dst`, after the links inside it.
    fn link(&mut self, e: &OptChainExpr, dst: usize, nils: &mut Vec<Patch>) -> R<()> {
        match &*e.base {
            OptChainBase::Member(mem) => {
                let m = self.mark();
                let obj = self.alloc(1, mem.span)?;
                self.chain_into(&mem.obj, obj, nils)?;
                if e.optional {
                    nils.push(self.jmp_nil(obj));
                }
                self.get_member(dst, obj, &mem.prop)?;
                self.release(m);
            }
            OptChainBase::Call(c) => {
                let m = self.mark();
                let w = self.window(arg_slots(&c.args), Some(dst), c.span)?;
                let method = self.callee_into(&c.callee, w, nils)?;
                if e.optional {
                    nils.push(self.jmp_nil(w));
                }
                self.call_args(&c.args, w, method, c.span)?;
                self.mov(dst, w);
                self.release(m);
            }
        }
        Ok(())
    }

    /// A call's callee into the window at `w`, and its object into `this` (`w + 3`) when it is a
    /// member: whether it is.
    fn callee_into(&mut self, callee: &Expr, w: usize, nils: &mut Vec<Patch>) -> R<bool> {
        let (mem, optional) = match callee {
            // A non-null assertion continues the chain.
            Expr::TsNonNull(n) => return self.callee_into(&n.expr, w, nils),
            Expr::OptChain(o) => match &*o.base {
                OptChainBase::Member(mem) => (mem, o.optional),
                OptChainBase::Call(_) => {
                    self.link(o, w, nils)?;
                    return Ok(false);
                }
            },
            _ => match unparen(callee) {
                // A parenthesised chain is a chain of its own, which still gives the call its
                // `this`.
                inner if link_of(inner).is_some() => return self.paren_callee(inner, w),
                Expr::Member(mem) => (mem, false),
                other => {
                    self.expr_to(other, w)?;
                    return Ok(false);
                }
            },
        };
        self.chain_into(&mem.obj, w + 3, nils)?;
        if optional {
            nils.push(self.jmp_nil(w + 3));
        }
        self.get_member(w, w + 3, &mem.prop)?;
        Ok(true)
    }

    /// `(a?.b)(...)`: the chain ends at the parenthesis, so a nullish link makes the callee
    /// undefined (the call then raises) instead of skipping the call.
    fn paren_callee(&mut self, inner: &Expr, w: usize) -> R<bool> {
        let mut own = Vec::new();
        let method = self.callee_into(inner, w, &mut own)?;
        self.nil_end(own, w)?;
        Ok(method)
    }

    /// A call whose callee is a parenthesised chain, `(a?.b)()` (`expr::call` sends it here).
    pub(super) fn paren_chain_call(&mut self, c: &CallExpr, callee: &Expr, dst: Option<usize>) -> R<()> {
        let m = self.mark();
        let w = self.window(arg_slots(&c.args), dst, c.span)?;
        let method = self.paren_callee(callee, w)?;
        self.call_args(&c.args, w, method, c.span)?;
        if let Some(d) = dst {
            self.mov(d, w);
        }
        self.release(m);
        Ok(())
    }
}
