//! `yield`, `yield*` and `await` (the VM's `interp/generator.rs` has what a generator is).
//!
//! `yield e` is `Yield` (the generator stops with the value) and `Resume`, where it continues.
//! How it continues is decided there at run time: with the value `next` sent, which is the value
//! of the `yield` expression; with an exception, raised at the `Resume`, so inside every `try`
//! the `yield` is in; or with a `return`, for which the code of `return <sent value>` is
//! compiled right after the `Resume` (the finalizers of the tries around the `yield`, then
//! `Ret`), as for a `return` statement at this place. The sent value arrives in a temporary of
//! its own: a `return` must not be seen in the variable the `yield` was to be assigned to.
//!
//! `await e` is a `Yield` that says it awaits (C = `GenStep::Await`), and a `Resume`: whatever
//! drives the frame (the realm's `async_start`, or an async generator's driver) continues it
//! with what the awaited promise settled to, or raises its reason there. Nothing returns from an
//! await, so it has no return path.
//!
//! In an async generator `yield e` awaits `e` first, and `return e` awaits `e` before the
//! finalizers run (`stmt.rs`). A `return(v)` sent to a `yield` is awaited by the driver before
//! the frame is resumed, so the return path after the `Resume` is the same as a sync one's.
//!
//! `yield* e` is a loop that hands what the generator is resumed with to the inner iterator and
//! its results back out (the VM's `interp/delegate.rs` has the layout): `ResumeRaw` takes the
//! sent value and the way it was sent as data, which the step instruction passes on. The loop
//! is no `try`: the language closes the inner iterator on no exception. When it is done, the
//! value is the expression's, or, when the generator was resumed with a `return`, what it
//! returns from there.

use tsundere_core::interp::{GenStep, ITER_REGS, ResumeMode, YIELD_DELEGATED};
use tsundere_core::opcode::{Op, enc_abc};
use tsundere_core::Value;
use swc_common::Span;
use swc_ecma_ast::*;

use super::{Compiler, Patch, R};

impl Compiler {
    pub(super) fn yield_expr(&mut self, y: &YieldExpr, dst: usize) -> R<()> {
        if !self.f().generator {
            return Err(self.err(y.span, "`yield` is only valid in a generator function"));
        }
        let m = self.mark();
        if y.delegate {
            let Some(arg) = &y.arg else { return Err(self.err(y.span, "`yield*` needs an operand")) };
            if self.f().asynk {
                self.yield_all_async(arg, y.span, dst)?;
            } else {
                self.yield_all(arg, y.span, dst)?;
            }
        } else {
            let v = match &y.arg {
                Some(e) => self.expr_any(e)?,
                None => {
                    let t = self.alloc(1, y.span)?;
                    self.emit(enc_abc(Op::LoadPrim, t as u32, 0, 0));
                    t
                }
            };
            // An async generator yields what its operand settles to.
            let v = if self.f().asynk { self.await_reg(v, y.span)? } else { v };
            let sent = self.yield_reg(v, y.span)?;
            self.mov(dst, sent);
        }
        self.release(m);
        Ok(())
    }

    /// `await e` in an async function or generator.
    pub(super) fn await_expr(&mut self, a: &AwaitExpr, dst: usize) -> R<()> {
        if !self.f().asynk {
            return Err(self.err(a.span, "`await` is only valid in an async function (there is no top-level `await` yet)"));
        }
        let m = self.mark();
        let v = self.expr_any(&a.arg)?;
        let sent = self.await_reg(v, a.span)?;
        self.mov(dst, sent);
        self.release(m);
        Ok(())
    }

    /// An await of R[v]: the register the settled value arrives in (a temporary; the caller owns
    /// the mark).
    pub(super) fn await_reg(&mut self, v: usize, span: Span) -> R<usize> {
        let live = self.mark();
        self.emit(enc_abc(Op::Yield, v as u32, live as u32, GenStep::Await as u32));
        let sent = self.alloc(1, span)?;
        self.emit(enc_abc(Op::Resume, sent as u32, 0, 0));
        self.emit(0);
        Ok(sent)
    }

    /// An await of R[v] whose value arrives in R[dst] (allocated, and kept across it).
    pub(super) fn await_into(&mut self, v: usize, dst: usize) {
        // The registers from the mark on are dead here: the generator does not keep them.
        let live = self.mark();
        self.emit(enc_abc(Op::Yield, v as u32, live as u32, GenStep::Await as u32));
        self.emit(enc_abc(Op::Resume, dst as u32, 0, 0));
        // `next` and a `return` (which no driver sends to an await) go on to the same place:
        // the jump is to the next instruction.
        self.emit(0);
    }

    /// `Yield R[v]`, `Resume`, and the return path: the register the sent value is in when the
    /// generator goes on (a temporary; the caller owns the mark).
    fn yield_reg(&mut self, v: usize, span: Span) -> R<usize> {
        let live = self.mark();
        self.emit(enc_abc(Op::Yield, v as u32, live as u32, GenStep::Yield as u32));
        let sent = self.alloc(1, span)?;
        let pos = self.emit(enc_abc(Op::Resume, sent as u32, 0, 0));
        self.emit(0);
        // `return(v)`: a `return` of the sent value, from here.
        let left = self.leave_tries(0)?;
        self.ret(sent);
        self.reenter_tries(left);
        let here = self.here();
        self.patch(Patch::Aux(pos), here)?;
        Ok(sent)
    }

    /// A jump taken when R[r] is not the int32 `n` (how a generator was resumed, `ResumeRaw`).
    fn jump_unless_int(&mut self, r: usize, n: i32, span: Span) -> R<Patch> {
        let pos = match self.kidx8v(Value::literal(n as f64)) {
            Some(k) => self.emit(enc_abc(Op::JNeK, r as u32, k as u32, 0)),
            None => {
                let m = self.mark();
                let t = self.alloc(1, span)?;
                self.load_num(t, n as f64)?;
                let pos = self.emit(enc_abc(Op::JNe, r as u32, t as u32, 0));
                self.release(m);
                pos
            }
        };
        self.emit(0);
        Ok(Patch::Aux(pos))
    }

    /// The registers of a `yield*`: the iterator, what was sent (the value, how), the step's
    /// outcome (two: the value or result object, and which it is). The operand is evaluated into
    /// the iterator's first register and the first value sent is undefined, as `next`'s.
    fn yield_all_start(&mut self, e: &Expr, span: Span, init: Op, res_regs: usize) -> R<(usize, usize, usize)> {
        let it = self.alloc(ITER_REGS, span)?;
        let recv = self.alloc(2, span)?;
        let res = self.alloc(res_regs, span)?;
        self.expr_to(e, it)?;
        self.emit(enc_abc(init, it as u32, 0, 0));
        self.emit(enc_abc(Op::LoadPrim, recv as u32, 0, 0));
        self.load_num(recv + 1, ResumeMode::Next as i32 as f64)?;
        Ok((it, recv, res))
    }

    /// After a `yield*` loop: R[res] is the expression's value into `dst`, or, when the generator
    /// was resumed with a `return`, what it returns.
    fn yield_all_end(&mut self, res: usize, recv: usize, dst: usize, span: Span) -> R<()> {
        let value = self.jump_unless_int(recv + 1, ResumeMode::Return as i32, span)?;
        let left = self.leave_tries(0)?;
        self.ret(res);
        self.reenter_tries(left);
        let here = self.here();
        self.patch(value, here)?;
        self.mov(dst, res);
        Ok(())
    }

    /// `yield* e` in a generator. The loop tests at the bottom: the step jumps back to the
    /// `Yield` with a value, and falls through when the inner iterator is done.
    fn yield_all(&mut self, e: &Expr, span: Span, dst: usize) -> R<()> {
        let (it, recv, res) = self.yield_all_start(e, span, Op::IterInit, 2)?;
        let enter = self.jmp();
        let top = self.here();
        let live = self.mark();
        self.emit(enc_abc(Op::Yield, res as u32, live as u32, YIELD_DELEGATED));
        self.emit(enc_abc(Op::ResumeRaw, recv as u32, 0, 0));
        let here = self.here();
        self.patch(enter, here)?;
        let step = self.emit(enc_abc(Op::Delegate, res as u32, it as u32, recv as u32));
        self.emit(0);
        self.patch(Patch::Aux(step), top)?;
        self.yield_all_end(res, recv, dst, span)
    }

    /// `yield* e` in an async generator: each result awaited, its value yielded.
    fn yield_all_async(&mut self, e: &Expr, span: Span, dst: usize) -> R<()> {
        let (it, recv, res) = self.yield_all_start(e, span, Op::AsyncIterInit, 1)?;
        let enter = self.jmp();
        let top = self.here();
        let live = self.mark();
        self.emit(enc_abc(Op::Yield, res as u32, live as u32, GenStep::Yield as u32));
        self.emit(enc_abc(Op::ResumeRaw, recv as u32, 0, 0));
        let here = self.here();
        self.patch(enter, here)?;
        let call = self.emit(enc_abc(Op::AsyncDelegate, res as u32, it as u32, recv as u32));
        self.emit(0);
        self.await_into(res, res);
        let step = self.emit(enc_abc(Op::AsyncDelegateStep, res as u32, 0, 0));
        self.emit(0);
        self.patch(Patch::Aux(step), top)?;
        let done = self.jmp();
        // The inner iterator has no method for what was sent: a `throw` closes it, then is the
        // protocol's TypeError; a `return` returns its value, awaited.
        let missing = self.here();
        self.patch(Patch::Aux(call), missing)?;
        let ret = self.jump_unless_int(recv + 1, ResumeMode::Throw as i32, span)?;
        self.async_close(it, span)?;
        self.emit(enc_abc(Op::IterCheck, 0, 0, 1));
        let here = self.here();
        self.patch(ret, here)?;
        let m = self.mark();
        let v = self.await_reg(res, span)?;
        let left = self.leave_tries(0)?;
        self.ret(v);
        self.reenter_tries(left);
        self.release(m);
        let here = self.here();
        self.patch(done, here)?;
        self.yield_all_end(res, recv, dst, span)
    }

    /// AsyncIteratorClose of the iterator at `it` on a way out that is no exception: its
    /// `return()` called and awaited, and the result checked to be an object.
    pub(super) fn async_close(&mut self, it: usize, span: Span) -> R<()> {
        let m = self.mark();
        let t = self.alloc(1, span)?;
        let pos = self.emit(enc_abc(Op::AsyncIterClose, t as u32, it as u32, 0));
        self.emit(0);
        self.await_into(t, t);
        self.emit(enc_abc(Op::IterCheck, t as u32, 0, 0));
        let here = self.here();
        self.patch(Patch::Aux(pos), here)?;
        self.release(m);
        Ok(())
    }

    /// AsyncIteratorClose of the iterator at `it` on the way out with an exception (which the
    /// caller raises again after it): its `return()` called and awaited, whatever either does
    /// ignored.
    pub(super) fn async_close_quiet(&mut self, it: usize, span: Span) -> R<()> {
        let m = self.mark();
        let t = self.alloc(2, span)?;
        let pos = self.emit(enc_abc(Op::AsyncIterClose, t as u32, it as u32, 1));
        self.emit(0);
        let live = self.mark();
        self.emit(enc_abc(Op::Yield, t as u32, live as u32, GenStep::Await as u32));
        self.emit(enc_abc(Op::ResumeRaw, t as u32, 0, 0));
        let here = self.here();
        self.patch(Patch::Aux(pos), here)?;
        self.release(m);
        Ok(())
    }
}
