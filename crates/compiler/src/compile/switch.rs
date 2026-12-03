//! `switch`: the discriminant into a register, then the `case` tests in source order, each a
//! strict-equality compare-and-jump to its clause (`===`: a number literal against the constant
//! table), then a jump to the `default` clause wherever it stands, or past the end. The clauses
//! follow, in source order, so control falls through from one into the next; `break` leaves
//! (`breaks` holds the `switch`), `continue` goes to the loop around it (`continues` does not).
//! Leaving through a `try` runs its finalizers as any jump does (`labels::jump_to`).
//!
//! The clauses of a `switch` are one block: a `let` / `const` / `class` / function declared
//! directly in a clause is in scope in all of them. A `case` can jump past code of an earlier
//! clause, so such a declaration can be skipped and its binding then read: textual order, on
//! which the dead-zone rule rests (`scope`, "The temporal dead zone"), no longer says what has
//! run. So the bindings are made before the jump (`declarations`: the functions hoisted, each
//! `let` / `const` / `class` undefined in its register or cell), and a clause that reads one
//! whose declaration was jumped over reads undefined where JS throws a ReferenceError (a known
//! difference, as an inner function's read of a local before its declaration is). A typed
//! binding has no such "not yet" value: one directly in a clause is rejected, and belongs in a
//! block `{ }`. A `var` is hoisted to the function (`vars`) and has no dead zone.

use tsundere_core::opcode::{Op, enc_abc};
use swc_ecma_ast::*;

use super::expr::const_num;
use super::stmt::erased;
use super::scope::{Binding, Kind};
use super::typed::Ty;
use super::{Compiler, JumpTarget, Patch, R};

impl Compiler {
    pub(super) fn switch(&mut self, sw: &SwitchStmt) -> R<()> {
        let declares = sw.cases.iter().flat_map(|c| &c.cons).any(|s| matches!(s, Stmt::Decl(d) if !erased(d) && !matches!(d, Decl::Var(v) if v.kind == VarDeclKind::Var)));
        let m = self.mark();
        let d = self.alloc(1, sw.span)?;
        self.expr_to(&sw.discriminant, d)?;
        if declares {
            // The block of the clauses, its bindings made before any clause is jumped to.
            self.f().scopes.push(Vec::new());
            self.declarations(sw.cases.iter().flat_map(|c| &c.cons))?;
            let locals: Vec<(Binding, Ty, Kind, Option<swc_common::BytePos>)> =
                self.f().scopes.last().unwrap().iter().map(|l| (l.b, l.ty, l.kind, l.from)).collect();
            for (b, ty, kind, from) in locals {
                if ty != Ty::Dyn {
                    let msg = "a typed declaration directly in a `case` clause is not supported (a `case` could jump past it): put the clause in a block `{ }`";
                    return Err(self.type_error(sw.span, msg, from.into_iter().collect()));
                }
                // A cell and a module slot start undefined; a register holds whatever was there.
                if let (Binding::Reg(r), Kind::Let | Kind::Const) = (b, kind) {
                    self.emit(enc_abc(Op::LoadPrim, r as u32, 0, 0));
                }
            }
        }
        let mut entries = Vec::new();
        for case in &sw.cases {
            entries.push(match &case.test {
                Some(t) => Some(self.case_test(d, t)?),
                None => None,
            });
        }
        let mut fallback = Some(self.jmp());
        let tries = self.f().tries.len();
        self.f().breaks.push(JumpTarget { jumps: Vec::new(), tries, labels: Vec::new(), plain: true });
        for (case, entry) in sw.cases.iter().zip(entries) {
            let here = self.here();
            match entry {
                Some(p) => self.patch(p, here)?,
                None => {
                    if let Some(j) = fallback.take() {
                        self.patch(j, here)?;
                    }
                }
            }
            for s in &case.cons {
                self.stmt(s)?;
            }
        }
        let end = self.here();
        if let Some(j) = fallback {
            self.patch(j, end)?;
        }
        let target = self.f().breaks.pop().unwrap();
        self.patch_all(target.jumps, end)?;
        if declares {
            self.f().scopes.pop();
        }
        self.release(m);
        Ok(())
    }

    /// `case t:`: a jump to the clause when R[d] === t.
    fn case_test(&mut self, d: usize, t: &Expr) -> R<Patch> {
        let m = self.mark();
        let k = match const_num(t) {
            Some(n) => self.kidx8(n),
            None => self.str_k8(t),
        };
        let pos = match k {
            Some(k) => self.emit(enc_abc(Op::JEqK, d as u32, k as u32, 0)),
            None => {
                let r = self.expr_any(t)?;
                self.emit(enc_abc(Op::JEq, d as u32, r as u32, 0))
            }
        };
        self.emit(0);
        self.release(m);
        Ok(Patch::Aux(pos))
    }
}
