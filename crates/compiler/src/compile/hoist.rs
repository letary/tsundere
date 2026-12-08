//! A module's constant read once in a function that reads it again and again.
//!
//! A module-level binding lives in a slot of the module, and each read of it in a function is an
//! instruction of its own (`GetMod`): the slot's value into a register, with its count, and what
//! the register held released. `scratch[0] + scratch[1] + scratch[2]` of a module's `const scratch
//! = new Float32Array(4)` read the slot three times, and tested three registers for a typed array;
//! a loop read it at every iteration. A local reads once, and compiled code tests a register that
//! holds one value throughout once (the JIT's invariant receivers): three such reads of a module's
//! array 6.3 ns compiled, of a local one 2.3.
//!
//! So a function that reads such a binding twice, or in a loop, reads it into a register of its
//! own at its start, and its code reads the register: a local of the binding's name, a constant,
//! with the binding's prediction. What is read so:
//!
//! - **A constant**: a `const`, or a `let` no code of the module writes (`infer::module_writes`:
//!   a minifier makes a `const` a `let`). Its slot holds one value from its declaration on, so a
//!   function sees the value its start saw. A function that runs before the declaration reads
//!   `undefined` there, as each of its reads did (docs/language.md, "Where it differs": the dead
//!   zone of a binding read from a function), and no declaration runs while it does: the
//!   module's code waits for it. Not so a generator or an async function, which the module's code
//!   resumes later: they read the slot each time.
//! - **Predicted an object the typed code reads** (`structs::Pred`): a typed array, a dense
//!   array, an array, a struct's instance or a hinted class's. A function, a class and a number
//!   are read as they were (a call by name and a `new` know their slot; a typed constant is its
//!   value).
//! - **Read by this function alone**: a name an inner function reads would be a cell, and a name
//!   the function declares anywhere is its own.

use std::collections::{HashMap, HashSet};

use swc_common::Span;
use swc_ecma_ast::*;
use swc_ecma_visit::{Visit, VisitWith};
use tsundere_core::opcode::{Op, enc_abx};

use super::scope::{Binding, Kind};
use super::structs::Pred;
use super::typed::Ty;
use super::{Body, Compiler, R};

/// The names a function's own code reads (how often, and whether in a loop) and the names it
/// declares anywhere; an inner function's code is not read (`FnCtx::captured` has its names).
#[derive(Default)]
struct Reads {
    reads: HashMap<String, (usize, bool)>,
    order: Vec<String>,
    declared: HashSet<String>,
    loops: usize,
}

impl Reads {
    fn in_loop(&mut self, visit: impl FnOnce(&mut Self)) {
        self.loops += 1;
        visit(self);
        self.loops -= 1;
    }
}

impl Visit for Reads {
    fn visit_ident(&mut self, id: &Ident) {
        let name = id.sym.as_str();
        match self.reads.get_mut(name) {
            Some(r) => {
                r.0 += 1;
                r.1 |= self.loops > 0;
            }
            None => {
                self.reads.insert(name.to_string(), (1, self.loops > 0));
                self.order.push(name.to_string());
            }
        }
    }
    fn visit_binding_ident(&mut self, b: &BindingIdent) {
        self.declared.insert(b.id.sym.to_string());
    }
    fn visit_fn_decl(&mut self, f: &FnDecl) {
        self.declared.insert(f.ident.sym.to_string());
    }
    fn visit_class_decl(&mut self, c: &ClassDecl) {
        self.declared.insert(c.ident.sym.to_string());
        c.class.visit_with(self);
    }
    fn visit_function(&mut self, _: &Function) {}
    fn visit_arrow_expr(&mut self, _: &ArrowExpr) {}
    fn visit_constructor(&mut self, _: &Constructor) {}
    fn visit_class_prop(&mut self, p: &ClassProp) {
        p.key.visit_with(self);
    }
    fn visit_private_prop(&mut self, _: &PrivateProp) {}
    fn visit_static_block(&mut self, _: &StaticBlock) {}
    fn visit_while_stmt(&mut self, s: &WhileStmt) {
        self.in_loop(|v| s.visit_children_with(v));
    }
    fn visit_do_while_stmt(&mut self, s: &DoWhileStmt) {
        self.in_loop(|v| s.visit_children_with(v));
    }
    fn visit_for_stmt(&mut self, s: &ForStmt) {
        s.init.visit_with(self);
        self.in_loop(|v| {
            s.test.visit_with(v);
            s.update.visit_with(v);
            s.body.visit_with(v);
        });
    }
    fn visit_for_in_stmt(&mut self, s: &ForInStmt) {
        s.left.visit_with(self);
        s.right.visit_with(self);
        self.in_loop(|v| s.body.visit_with(v));
    }
    fn visit_for_of_stmt(&mut self, s: &ForOfStmt) {
        s.left.visit_with(self);
        s.right.visit_with(self);
        self.in_loop(|v| s.body.visit_with(v));
    }
}

impl Compiler {
    /// Reads the module's constants the function being compiled reads twice or in a loop into
    /// registers of its own (see the module comment): after its parameters are declared, before
    /// its body.
    pub(super) fn hoist_module_consts(&mut self, body: &Body, span: Span) -> R<()> {
        if !self.infers() || self.fns.len() < 2 || self.f().generator || self.f().asynk || std::env::var_os("TSUN_HOIST").is_some_and(|v| v == "0") {
            return Ok(());
        }
        let mut reads = Reads::default();
        match body {
            Body::Block(stmts) => stmts.visit_with(&mut reads),
            Body::Expr(e) => e.visit_with(&mut reads),
        }
        for name in &reads.order {
            let (n, in_loop) = reads.reads[name];
            if (n < 2 && !in_loop) || reads.declared.contains(name) || self.f().captured.contains(name) {
                continue;
            }
            // The module's own binding: not one of this function or of a function around it.
            let Some((l, false)) = self.find(name) else { continue };
            let Binding::Slot(slot) = l.b else { continue };
            let constant = match l.kind {
                Kind::Const => true,
                Kind::Let => self.structs.module_written.as_ref().is_some_and(|w| !w.contains(name)),
                _ => false,
            };
            let pred = match l.pred {
                Pred::Dense(k, _) => Pred::Dense(k, false),
                p @ (Pred::Typed(_) | Pred::Array | Pred::Elems(_) | Pred::Inst(_) | Pred::Likely(_) | Pred::Obj(_)) => p,
                _ => continue,
            };
            if !constant || l.ty != Ty::Dyn || self.is_typed_fn(l.b) {
                continue;
            }
            let Binding::Reg(r) = self.declare(name, Ty::Dyn, Kind::Const, false, span)? else { continue };
            let s = self.bx(slot, "more than 65536 module-level bindings")?;
            self.emit(enc_abx(Op::GetMod, r as u32, s));
            if let Some(local) = self.f().scopes.last_mut().and_then(|sc| sc.iter_mut().rev().find(|l| &l.name == name)) {
                local.ready = true;
                local.pred = pred;
            }
        }
        Ok(())
    }
}
