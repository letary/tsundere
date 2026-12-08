//! `do..while`, `for..of` and `for..in`. Like `loop_`, each tests at the bottom, so an iteration
//! costs one conditional jump.
//!
//! `do..while` runs its body before the first test, so the loop-counter proof (`counter`), which
//! counts on a step running at most once per passed test, is not asked for it: an `i32` step in
//! one is rejected as any unproven step is.
//!
//! `for..of` and `for..in` keep their iterator in registers below the body's (`ITER_REGS` /
//! `FOR_IN_REGS`, the VM's `interp::iter`): `IterInit` / `ForIn` once, then `IterNext` /
//! `ForInNext` at the bottom, which jumps back to the top with the next value. The VM's iterator
//! is the one place that knows how a value is iterated.
//!
//! A `for..of` that is left before its iterator is done closes it: the loop is compiled as a
//! `try` whose finalizer is `IterClose` (`tries::iter_range`), so a `break`, a `return`, a
//! `continue` of an outer loop and an exception each close it on the way out, while the loop's
//! own `continue` and its normal end do not (the break target is outside that range, the
//! continue target inside).
//!
//! `for await` (in an async function or generator) is the same loop over an async iterator
//! (`AsyncIterInit`, the VM's `interp/iter_async.rs`): its step is the `next()` call, an await of
//! what it returns, and the result's `done` and `value` (`AsyncIterNext`, `AsyncIterStep`); its
//! finalizer awaits the iterator's `return()` (`tries::Finalizer::AsyncIterClose`).
//!
//! The head:
//!
//! - `let` / `const`: a binding per iteration. The names are declared before the value to iterate
//!   is evaluated, in their dead zone (`for (const x of x)` throws, as in JS), and every captured
//!   one gets a fresh cell at the top of each iteration, so a closure keeps its iteration's value.
//!   A plain name in a register receives the value directly. So does a pair of them in a `for..of`
//!   (`pair_names`): `IterNextPair` steps the iterator and binds both, with no array taken apart
//!   in the loop's code (the VM's `interp::iter`, `step_pair`).
//! - anything else (a `var`, a variable declared outside, a member, a pattern) is assigned each
//!   value (`patterns`). A typed (`f64` / `i32`) variable is rejected there: nothing proves the
//!   type of what an iterator yields. The loop-counter proof counts such a head as a write to
//!   every name (`counter::Writes`).

use tsundere_core::interp::{FOR_IN_REGS, ITER_REGS};
use tsundere_core::opcode::{Op, enc_abc};
use swc_common::{Span, Spanned};
use swc_ecma_ast::*;

use super::patterns::Mode;
use super::scope::{Binding, Resolved};
use super::typed::{Ty, ann_ty};
use super::{Compiler, Patch, R};

/// The loops `for_each` compiles.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Each {
    Of,
    Await,
    In,
}

impl Compiler {
    pub(super) fn do_while(&mut self, d: &DoWhileStmt) -> R<()> {
        let top = self.here();
        self.push_loop_targets();
        self.sub_stmt(&d.body)?;
        let cont = self.here();
        let back = self.cond(&d.test, true)?;
        self.patch_all(back, top)?;
        self.pop_loop_targets(cont)
    }

    pub(super) fn for_of(&mut self, f: &ForOfStmt) -> R<()> {
        if f.is_await && !self.f().asynk {
            return Err(self.err(f.span, "`for await` is only valid in an async function (there is no top-level `await` yet)"));
        }
        self.for_each(&f.left, &f.right, &f.body, f.span, if f.is_await { Each::Await } else { Each::Of })
    }

    pub(super) fn for_in(&mut self, f: &ForInStmt) -> R<()> {
        self.for_each(&f.left, &f.right, &f.body, f.span, Each::In)
    }

    /// `for (left of right) body`, `for await`, or `in`.
    fn for_each(&mut self, left: &ForHead, right: &Expr, body: &Stmt, span: Span, each: Each) -> R<()> {
        let keys = each == Each::In;
        let asynk = each == Each::Await;
        let m = self.mark();
        self.f().scopes.push(Vec::new());
        // The target of each value, and whether it is a declaration of the loop's own.
        let (pat, decl) = match left {
            ForHead::VarDecl(v) => {
                let [d] = &v.decls[..] else {
                    return Err(self.err(v.span, "a `for..of` / `for..in` head declares one binding"));
                };
                if d.init.is_some() {
                    return Err(self.err(d.span, "a `for..of` / `for..in` head cannot have an initialiser"));
                }
                if let Pat::Ident(id) = &d.name
                    && ann_ty(id.type_ann.as_deref()) != Ty::Dyn
                {
                    return Err(self.err(id.span(), "a `for..of` / `for..in` head cannot be f64 / i32: nothing proves the type of the values"));
                }
                let decl = v.kind != VarDeclKind::Var;
                // `let` / `const`: declared here, not ready until each value is bound.
                self.declare_vars(v)?;
                (&d.name, decl)
            }
            ForHead::Pat(p) => (&**p, false),
            ForHead::UsingDecl(u) => return Err(self.err(u.span, "`using` is not supported")),
        };
        let it = self.alloc(if keys { FOR_IN_REGS } else { ITER_REGS }, span)?;
        // Where an exception that leaves a `for..of` waits while its iterator is closed.
        let thrown = if keys { None } else { Some(self.alloc(1, span)?) };
        // A `for await` step's result, and the iterator while that is awaited.
        let res = if asynk { self.alloc(2, span)? } else { 0 };
        self.expr_to(right, it)?;
        let init = match each {
            Each::In => Op::ForIn,
            Each::Of => Op::IterInit,
            Each::Await => Op::AsyncIterInit,
        };
        self.emit(enc_abc(init, it as u32, 0, 0));
        // A plain declared name in a register takes each value directly; two of them in an array
        // pattern of a `for..of` take its first two (`IterNextPair`).
        let direct = match (decl, pat) {
            (true, Pat::Ident(id)) => match self.resolve(id.id.sym.as_str()) {
                Some(Resolved::Reg(r)) => Some(r),
                _ => None,
            },
            _ => None,
        };
        let pair = match (decl, pat, each) {
            (true, Pat::Array(arr), Each::Of) => self.pair_names(arr),
            _ => None,
        };
        let v = match (direct, pair) {
            (Some(r), _) => r,
            // Unused: the instruction writes the names.
            (None, Some((r, _))) => r,
            (None, None) => self.alloc(1, span)?,
        };
        let enter = self.jmp();
        self.push_loop_targets();
        if thrown.is_some() {
            self.iter_range(it, asynk);
            // The loop's own `continue` stays inside the range: it does not close the iterator.
            self.f().continues.last_mut().unwrap().tries += 1;
        }
        let top = self.here();
        if decl {
            // A fresh cell per iteration for each captured binding of the head.
            let cells: Vec<usize> = self
                .f()
                .scopes
                .last()
                .unwrap()
                .iter()
                .filter_map(|l| match l.b {
                    Binding::Cell(r) => Some(r),
                    _ => None,
                })
                .collect();
            for r in cells {
                self.emit(enc_abc(Op::NewCell, r as u32, 0, 0));
            }
            match (direct, pair) {
                (Some(_), _) => {
                    let Pat::Ident(id) = pat else { unreachable!() };
                    self.set_ready(id.id.sym.as_str());
                }
                (None, Some(_)) => {
                    let Pat::Array(arr) = pat else { unreachable!() };
                    for el in arr.elems.iter().flatten() {
                        let Pat::Ident(id) = el else { unreachable!() };
                        self.set_ready(id.id.sym.as_str());
                    }
                }
                (None, None) => self.pattern(pat, v, Mode::Declare)?,
            }
        } else {
            let mode = match left {
                ForHead::VarDecl(_) => Mode::Var,
                _ => Mode::Assign,
            };
            self.pattern(pat, v, mode)?;
        }
        self.sub_stmt(body)?;
        let cont = self.here();
        self.patch(enter, cont)?;
        let pos = if asynk {
            self.emit(enc_abc(Op::AsyncIterNext, res as u32, it as u32, 0));
            self.await_into(res, res);
            self.emit(enc_abc(Op::AsyncIterStep, v as u32, res as u32, it as u32))
        } else if let Some((first, second)) = pair {
            self.emit(enc_abc(Op::IterNextPair, first as u32, second as u32, it as u32))
        } else {
            self.emit(enc_abc(if keys { Op::ForInNext } else { Op::IterNext }, v as u32, it as u32, 0))
        };
        self.emit(0);
        self.patch(Patch::Aux(pos), top)?;
        if let Some(reg) = thrown {
            self.iter_range_end(it, reg, asynk)?;
        }
        self.pop_loop_targets(cont)?;
        self.f().scopes.pop();
        self.release(m);
        Ok(())
    }

    /// The registers of `[a, b]` when that is a loop head's pattern `IterNextPair` binds: two
    /// elements, each a name with no default and no annotation, each in a register (one a closure
    /// captures is a cell, fresh at each iteration: the pattern's own code stores it). Anything
    /// else (a hole, a default, a rest, a nested pattern, one name or three, an annotation) is the
    /// pattern's code.
    fn pair_names(&mut self, arr: &ArrayPat) -> Option<(usize, usize)> {
        if arr.type_ann.is_some() || arr.optional {
            return None;
        }
        let [Some(Pat::Ident(a)), Some(Pat::Ident(b))] = &arr.elems[..] else { return None };
        let reg = |c: &mut Compiler, id: &BindingIdent| match (&id.type_ann, id.id.optional) {
            (None, false) => match c.resolve(id.id.sym.as_str()) {
                Some(Resolved::Reg(r)) => Some(r),
                _ => None,
            },
            _ => None,
        };
        let (ra, rb) = (reg(self, a)?, reg(self, b)?);
        (ra != rb).then_some((ra, rb))
    }
}
