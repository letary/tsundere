//! `throw`, `try`, and the jumps that leave a `try` (`return`, `break`, `continue`).
//!
//! A `try` executes nothing on entry: what it compiles to, besides its blocks, are entries of the
//! function's handler table (`tsundere_core::Handler`): an exception raised by an instruction in a
//! range goes to the handler's register, and the function continues at its target. Entries are
//! listed innermost first; a `try` adds its own when it is finished, after every `try` inside it.
//!
//! `try { B } catch (e) { C } finally { F }` is laid out as
//!
//! ```text
//!   B             catch range -> C, finally range -> the exception path of F
//!   F             (the normal path)
//!   Jmp end
//!   C             finally range; `e` is the catch range's register
//!   F
//!   Jmp end
//!   F             the exception path: the exception is in the finally range's register
//!   Throw it
//! end:
//! ```
//!
//! `finally` is compiled by duplication: no subroutine opcodes. Besides the two copies above, a
//! `return`, `break` or `continue` that leaves a `try` runs the finalizers it crosses inline,
//! innermost first, then jumps (`leave_tries`); a `return` has evaluated its value into a
//! temporary before them, since a finalizer can change what it reads.
//!
//! A copy is compiled as if it stood where its `try` is: the scopes and the jump targets opened
//! between the `try` and the jump are hidden while it compiles (`TryCtx::at`, `hide_above`), so
//! its names resolve to the bindings the `finally` block sees and its own `break` / `continue`
//! leave the loops around the `try`. Anything compiled from the AST more than once must not
//! carry state from one copy to the next: the loop-counter proofs are dropped when their loop is
//! finished (`loop_`).
//!
//! The invariant the ranges keep: an inlined copy of a finalizer is covered by none of the ranges
//! of its own `try` or of the tries inside it (an exception there would be caught by the `try`
//! whose `finally` is running, or run `F` twice), and by those of the tries around it. So a copy
//! in the middle of a range splits it, and one `try` can produce several entries. The registers
//! that receive the exception are allocated before `B` and kept until the handler code is done,
//! so nothing live is in them when an exception arrives.

use tsundere_core::Handler;
use tsundere_core::opcode::{Op, enc_abc};
use std::rc::Rc;
use swc_ecma_ast::*;

use super::patterns::Mode;
use super::scope::{Binding, Kind, Local};
use super::typed::Ty;
use super::{Compiler, Depth, R};

/// The instructions a handler covers so far: closed segments, and the start of an open one.
#[derive(Default)]
struct Cover {
    segs: Vec<(usize, usize)>,
    open: Option<usize>,
}

impl Cover {
    fn opened(at: usize) -> Cover {
        Cover { segs: Vec::new(), open: Some(at) }
    }

    /// Ends the open segment at `here`; whether there was one.
    fn close(&mut self, here: usize) -> bool {
        match self.open.take() {
            Some(start) => {
                if start < here {
                    self.segs.push((start, here));
                }
                true
            }
            None => false,
        }
    }
}

/// What runs on every way out of a `try`.
#[derive(Clone)]
pub(super) enum Finalizer {
    /// A `finally` block.
    Block(Rc<BlockStmt>),
    /// A `for..of` loop's: the iterator in these registers is closed (`IterClose`).
    IterClose(usize),
    /// A `for await` loop's: the async iterator in these registers is closed, its `return()`
    /// awaited (`generators::async_close`).
    AsyncIterClose(usize),
}

/// A `try` being compiled, or a `for..of` (which is one with an iterator to close and no block).
pub(super) struct TryCtx {
    /// Open while the block is compiled (a `try` without `catch` never opens it).
    catch: Cover,
    /// The finalizer, and its range: open while the block and the catch clause are compiled.
    finally: Option<(Finalizer, Cover)>,
    /// The scopes and jump targets open at the `try`: a copy of the finalizer is compiled as if
    /// it were there.
    at: Depth,
}

impl TryCtx {
    pub(super) fn has_finally(&self) -> bool {
        self.finally.is_some()
    }

    /// Closes both ranges at `here`; which ones were open.
    fn close(&mut self, here: usize) -> [bool; 2] {
        [self.catch.close(here), self.finally.as_mut().is_some_and(|(_, c)| c.close(here))]
    }

    fn reopen(&mut self, open: [bool; 2], here: usize) {
        if open[0] {
            self.catch.open = Some(here);
        }
        if open[1]
            && let Some((_, c)) = &mut self.finally
        {
            c.open = Some(here);
        }
    }
}

/// The tries a jump left, taken off the stack, with the ranges that were open (`reenter_tries`).
pub(super) type Left = Vec<(TryCtx, [bool; 2])>;

impl Compiler {
    /// `throw e`: one instruction.
    pub(super) fn throw_stmt(&mut self, t: &ThrowStmt) -> R<()> {
        let m = self.mark();
        let r = self.expr_any(&t.arg)?;
        self.emit(enc_abc(Op::Throw, r as u32, 0, 0));
        self.release(m);
        Ok(())
    }

    pub(super) fn try_stmt(&mut self, t: &TryStmt) -> R<()> {
        let m = self.mark();
        let catch_reg = match &t.handler {
            Some(_) => Some(self.alloc(1, t.span)?),
            None => None,
        };
        let fin_reg = match &t.finalizer {
            Some(_) => Some(self.alloc(1, t.span)?),
            None => None,
        };
        let fin = t.finalizer.as_ref().map(|f| Rc::new(f.clone()));
        let start = self.here();
        let ctx = TryCtx {
            catch: if catch_reg.is_some() { Cover::opened(start) } else { Cover::default() },
            finally: fin.clone().map(|f| (Finalizer::Block(f), Cover::opened(start))),
            at: self.f().depth(),
        };
        self.f().tries.push(ctx);
        self.scoped(&t.block.stmts)?;
        let mut ctx = self.f().tries.pop().unwrap();
        let here = self.here();
        ctx.close(here);
        if let Some(f) = &fin {
            self.scoped(&f.stmts)?;
        }
        let mut ends = Vec::new();
        let mut catch_target = None;
        if let Some(h) = &t.handler {
            ends.push(self.jmp());
            let target = self.here();
            catch_target = Some(target);
            // A `return` in the catch clause still crosses the finalizer.
            ctx.reopen([false, true], target);
            self.f().tries.push(ctx);
            self.catch_clause(h, catch_reg.unwrap())?;
            ctx = self.f().tries.pop().unwrap();
            let here = self.here();
            ctx.close(here);
            if let Some(f) = &fin {
                self.scoped(&f.stmts)?;
            }
        }
        let mut fin_target = None;
        if let Some(f) = &fin {
            ends.push(self.jmp());
            fin_target = Some(self.here());
            self.scoped(&f.stmts)?;
            self.emit(enc_abc(Op::Throw, fin_reg.unwrap() as u32, 0, 0));
        }
        let end = self.here();
        self.patch_all(ends, end)?;
        // The catch range first: it lies inside the finally range.
        let mut entries: Vec<(usize, usize, usize, usize)> = Vec::new();
        if let (Some(target), Some(reg)) = (catch_target, catch_reg) {
            entries.extend(ctx.catch.segs.iter().map(|&(s, e)| (s, e, target, reg)));
        }
        if let (Some(target), Some(reg), Some((_, c))) = (fin_target, fin_reg, &ctx.finally) {
            entries.extend(c.segs.iter().map(|&(s, e)| (s, e, target, reg)));
        }
        let handlers = &mut self.f().handlers;
        for (start, end, target, reg) in entries {
            handlers.push(Handler { start: start as u32, end: end as u32, target: target as u32, reg: reg as u8 });
        }
        self.release(m);
        Ok(())
    }

    /// The catch clause: its binding is the register the exception arrives in (moved to a fresh
    /// cell when a closure captures it, so each catch gets its own).
    fn catch_clause(&mut self, h: &CatchClause, reg: usize) -> R<()> {
        let m = self.mark();
        self.f().scopes.push(Vec::new());
        match &h.param {
            None => {}
            Some(Pat::Ident(id)) => {
                let name = id.id.sym.as_str();
                let b = if self.f().captured.contains(name) {
                    self.fresh_cell(reg, Ty::Dyn, id.span)?;
                    Binding::Cell(reg)
                } else {
                    Binding::Reg(reg)
                };
                let l = Local { name: name.to_string(), b, ty: Ty::Dyn, ready: true, kind: Kind::Catch, from: None, pred: Default::default(), inf: Default::default(), class_of: None };
                self.f().scopes.last_mut().unwrap().push(l);
            }
            Some(p) => {
                self.declare_pattern(p, Kind::Catch)?;
                self.pattern(p, reg, Mode::Declare)?;
            }
        }
        self.body(&h.body.stmts)?;
        self.f().scopes.pop();
        self.release(m);
        Ok(())
    }

    /// Opens the range of a `for..of` (`for await`: `asynk`) whose iterator is in the registers
    /// at `it`: every jump that leaves the loop from here on closes the iterator first
    /// (`leave_tries`), and an exception goes to the handler `iter_range_end` makes.
    pub(super) fn iter_range(&mut self, it: usize, asynk: bool) {
        let start = self.here();
        let close = if asynk { Finalizer::AsyncIterClose(it) } else { Finalizer::IterClose(it) };
        let ctx = TryCtx { catch: Cover::default(), finally: Some((close, Cover::opened(start))), at: self.f().depth() };
        self.f().tries.push(ctx);
    }

    /// Closes the range `iter_range` opened and emits its handler: the exception arrives in
    /// `reg`, the iterator is closed without raising (an async one's `return()` awaited), and
    /// the exception goes on. The code before it jumps over the handler.
    pub(super) fn iter_range_end(&mut self, it: usize, reg: usize, asynk: bool) -> R<()> {
        let mut ctx = self.f().tries.pop().unwrap();
        let here = self.here();
        ctx.close(here);
        let over = self.jmp();
        let target = self.here();
        if asynk {
            let span = self.f().span;
            self.async_close_quiet(it, span)?;
        } else {
            self.emit(enc_abc(Op::IterClose, it as u32, 0, 1));
        }
        self.emit(enc_abc(Op::Throw, reg as u32, 0, 0));
        let end = self.here();
        self.patch(over, end)?;
        if let Some((_, c)) = &ctx.finally {
            let handlers = &mut self.f().handlers;
            for &(s, e) in &c.segs {
                handlers.push(Handler { start: s as u32, end: e as u32, target: target as u32, reg: reg as u8 });
            }
        }
        Ok(())
    }

    /// Whether a jump out of the tries from `to` on crosses a finalizer.
    pub(super) fn crosses_finally(&mut self, to: usize) -> bool {
        self.f().tries[to..].iter().any(TryCtx::has_finally)
    }

    /// Before a jump out of the open tries from `to` on: runs their finalizers inline, innermost
    /// first. The ranges of each crossed `try` close before its own finalizer, so the copy is
    /// covered only by the tries around that `try`; a copy is compiled with the tries, scopes and
    /// jump targets that were open at its `try`. The caller emits the jump, then `reenter_tries`.
    pub(super) fn leave_tries(&mut self, to: usize) -> R<Left> {
        let mut left = Vec::new();
        if !self.crosses_finally(to) {
            return Ok(left);
        }
        while self.f().tries.len() > to {
            let mut t = self.f().tries.pop().unwrap();
            let here = self.here();
            let open = t.close(here);
            match t.finally.as_ref().map(|(f, _)| f.clone()) {
                Some(Finalizer::Block(body)) => {
                    let hidden = self.f().hide_above(t.at);
                    let r = self.scoped(&body.stmts);
                    self.f().unhide(hidden);
                    r?;
                }
                Some(Finalizer::IterClose(it)) => {
                    self.emit(enc_abc(Op::IterClose, it as u32, 0, 0));
                }
                Some(Finalizer::AsyncIterClose(it)) => {
                    let span = self.f().span;
                    self.async_close(it, span)?;
                }
                None => {}
            }
            left.push((t, open));
        }
        Ok(left)
    }

    /// Closes the ranges of every open `try` here, for code that none of them may catch (a
    /// derived constructor's check of what it returns); `resume_ranges` opens them again.
    pub(super) fn suspend_ranges(&mut self) -> Vec<[bool; 2]> {
        let here = self.here();
        self.f().tries.iter_mut().map(|t| t.close(here)).collect()
    }

    pub(super) fn resume_ranges(&mut self, open: Vec<[bool; 2]>) {
        let here = self.here();
        for (t, open) in self.f().tries.iter_mut().zip(open) {
            t.reopen(open, here);
        }
    }

    /// After the jump: the tries `leave_tries` took are open again from here.
    pub(super) fn reenter_tries(&mut self, left: Left) {
        let here = self.here();
        for (mut t, open) in left.into_iter().rev() {
            t.reopen(open, here);
            self.f().tries.push(t);
        }
    }
}
