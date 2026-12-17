//! Bindings and name resolution: declaring a name, finding where it lives seen from the function
//! being compiled (`resolve`, which adds the upvalues an inner function needs), loading and
//! storing it.
//!
//! A local that an inner function mentions lives in a heap cell from its declaration on
//! (`NewCell` at the start of its block, so a loop body gets a fresh one per iteration); the
//! register holds the cell. An inner function reaches it as an upvalue of its closure. Which
//! locals those are is decided before the function is compiled (`Captures`): a name an inner
//! function uses without declaring it itself.
//!
//! Module-scope declarations are slots (`GetMod` / `SetMod`), resolved here, never looked up by
//! name at run time.
//!
//! # The temporal dead zone
//!
//! A `let` / `const` is read or written only after its declaration has run. This is the rule that
//! makes "a register always holds a valid value" true for locals: the register of a declared but
//! not yet initialised local holds whatever an earlier temporary left there (a stale object, a
//! call window's raw return address), and nothing may read it.
//!
//! - In its own function, by the textual order: a binding is `ready` once its declaration has
//!   been compiled (`set_ready`). A reference compiled before that runs before the initialiser,
//!   so an untyped one compiles to `throw new ReferenceError(...)` (`in_tdz`, `throw_tdz`), as
//!   JS does, at no cost to correct code; a typed one is a compile error (`check_use`).
//!   Textual order is exact only because every construct runs its parts in source order or
//!   re-runs a whole block. A `switch` breaks it, since a `case` can jump past a declaration in
//!   the same block to a later reference: the clauses' bindings are made before the jump, and a
//!   read of one whose declaration was jumped over reads `undefined` where JS throws; a typed one
//!   directly in a `case` clause is rejected (`switch`). A `var` has no dead zone (`vars`).
//! - An inner function reaches a local only through a cell, created at the start of the local's
//!   block (`declare`) holding `undefined` (a typed one: a zero of its type), so it reads that
//!   where JS would throw, and writes it (a known difference, `exc-tdz.js`; `limits.rs`). A
//!   module-level function reads a module slot, which starts as `undefined` the same way.
//!
//! A module-level `const` of a number (`expr::const_num`'s literal) is read as that number where
//! its declaration is known to have run (`module_const`), and so has no dead zone to keep there:
//! in the module's own code after the declaration (the textual order), and in any function when
//! nothing can run before the declaration, every module statement before it inert (a function or
//! a type declared, a class whose definition evaluates nothing, a `let` / `const` of literals,
//! names, functions and such classes: `structs::prepare::inert`, a class's static initialiser
//! reading no name). A function that runs before the declaration elsewhere reads the slot as it
//! always did: `undefined`, or a zero of an inferred or declared type. The slot is written as
//! ever: the module's exports, a debugger and a host read it.
//!
//! `check_use` also rejects any use of a function with a typed signature other than a direct call
//! (see `stmt`). Redeclaring a name in one scope is rejected as JS rejects it (`declare`), and
//! assigning a `const` is a compile error (`check_assign`) where JS raises a TypeError.

use tsundere_core::opcode::{Op, enc_abc, enc_abx};
use std::collections::HashSet;
use swc_common::{BytePos, Span};
use swc_ecma_ast::*;
use swc_ecma_visit::{Visit, VisitWith};

use super::patterns::bound_names;
use super::stmt::erased;
use super::typed::{Ty, zero};

/// `NewCell`'s B for a variable of type `ty`: what the cell holds, for good (the VM's
/// `CELL_DYN` & co.: a typed cell starts as a zero of its type).
fn cell_ty(ty: Ty) -> u32 {
    match ty {
        Ty::Dyn => tsundere_core::interp::CELL_DYN,
        Ty::F64 => tsundere_core::interp::CELL_F64,
        Ty::I32 => tsundere_core::interp::CELL_I32,
    }
}
use super::{Body, Compiler, R};

/// A module-level `const` whose initialiser is a number (`expr::const_num`): the number its slot
/// holds, as its type converts it, and whether no code can run before its declaration (see "The
/// temporal dead zone").
#[derive(Clone, Copy)]
pub(super) struct ModConst {
    pub(super) n: f64,
    pub(super) early: bool,
}

/// The value a slot of type `ty` holds after a declaration stores the number `n` in it (an `i32`
/// one only an int32: `note_module_consts`).
pub(super) fn slot_value(n: f64, ty: Ty) -> tsundere_core::Value {
    use tsundere_core::Value;
    match ty {
        Ty::F64 => Value::number(n),
        Ty::I32 => Value::int(n as i32),
        Ty::Dyn => Value::literal(n),
    }
}

/// Whether a module statement before a constant's declaration lets no code run, so that no function
/// can run before the declaration: `prepare::inert`, but a class's static initialiser reads no name
/// (it runs at the class's definition, and could read the constant itself); or a type, an ambient
/// declaration, a literal's statement (`"use strict"`).
fn quiet(s: &Stmt) -> bool {
    struct Reads(bool);
    impl Visit for Reads {
        fn visit_class_prop(&mut self, p: &ClassProp) {
            if p.is_static && let Some(v) = &p.value {
                self.0 |= names_any(v);
            }
            p.visit_children_with(self);
        }
        fn visit_private_prop(&mut self, p: &PrivateProp) {
            if p.is_static && let Some(v) = &p.value {
                self.0 |= names_any(v);
            }
            p.visit_children_with(self);
        }
    }
    fn names_any(e: &Expr) -> bool {
        struct Names(bool);
        impl Visit for Names {
            fn visit_ident(&mut self, _: &Ident) {
                self.0 = true;
            }
        }
        let mut n = Names(false);
        e.visit_with(&mut n);
        n.0
    }
    match s {
        Stmt::Decl(d) if erased(d) => true,
        Stmt::Expr(e) => matches!(&*e.expr, Expr::Lit(_)),
        s if super::structs::prepare::inert(s) => {
            let mut r = Reads(false);
            s.visit_with(&mut r);
            !r.0
        }
        _ => false,
    }
}
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Binding {
    Reg(usize),
    /// The register holds a cell.
    Cell(usize),
    Slot(usize),
}

/// Where a name lives, seen from the function being compiled.
#[derive(Clone, Copy)]
pub(super) enum Resolved {
    Reg(usize),
    Cell(usize),
    Slot(usize),
    /// A captured cell of the running closure.
    Up(usize),
}

/// What declared a name: what may redeclare it and whether it can be assigned.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Kind {
    Let,
    Const,
    Function,
    Param,
    Catch,
    /// A `var`: one binding for its whole function, ready from the start (`vars`).
    Var,
    /// A builtin global (`print`, `Math`, ...): a module-level declaration may shadow it.
    Global,
}

/// A name in scope.
pub(super) struct Local {
    pub(super) name: String,
    pub(super) b: Binding,
    pub(super) ty: Ty,
    /// Its declaration has run (see "The temporal dead zone"): a `let` / `const` is not ready
    /// until its declaration has been compiled; every other kind is ready from the start.
    pub(super) ready: bool,
    pub(super) kind: Kind,
    /// The entry of a bundler's table its type came from (`table`), to blame for an error.
    pub(super) from: Option<BytePos>,
    /// What it is predicted to hold (`structs`): a hint, never a type.
    pub(super) pred: super::structs::Pred,
    /// What the inference knows of it (`infer`).
    pub(super) inf: Inf,
    /// A class expression's own name, bound inside it (a constant): the class at this position
    /// (`fresh`).
    pub(super) class_of: Option<BytePos>,
}

/// What the inference (`infer`) knows of a local: whether its type is inferred (no declaration
/// says it), the candidate it is while a function's locals are being inferred, and the range of
/// its values when they are integers known to lie in one (a constant's, a proved loop counter's
/// while its loop is compiled: `counter`).
#[derive(Clone, Copy, Default)]
pub(super) struct Inf {
    pub(super) inferred: bool,
    pub(super) cand: Option<usize>,
    pub(super) range: Option<(i64, i64)>,
    /// Dynamic, but always a number (`infer::Decided::numeric`): an index of it runs no code.
    pub(super) numeric: bool,
    /// A typed field a bundler wrote out as this local (`table::TypeTable::field_locals`):
    /// typed, and a value written to it is converted as the field's write converted it
    /// (`typed::stored_to`).
    pub(super) stored: bool,
}

/// Finds the names a function's inner functions use from it: an identifier inside a nested
/// function that resolves to a declaration of the analysed function itself, or to nothing this
/// pass can see (kept, which only costs a cell if the name turns out to be a local). `this` (and
/// `super`, which reads it) inside arrow functions only is the analysed function's `this`, named
/// "this" here; `new.target` and `super(...)` there are its new target, "%nt". A class's
/// constructor, field initialisers and static blocks are nested functions
/// (its methods, and an object literal's, are `Function` nodes).
pub(super) struct Captures {
    /// Declared names per open scope, with the function depth the scope belongs to.
    scopes: Vec<(HashSet<String>, usize)>,
    depth: usize,
    /// How many of the nested functions entered are not arrows (each has its own `this`).
    own_this: usize,
    names: HashSet<String>,
}

impl Captures {
    pub(super) fn of(params: &[Pat], body: &Body) -> HashSet<String> {
        let mut c = Captures { scopes: vec![(HashSet::new(), 0)], depth: 0, own_this: 0, names: HashSet::new() };
        c.declare_pats(params.iter());
        // Defaults can hold functions too.
        params.visit_with(&mut c);
        match body {
            Body::Block(stmts) => {
                c.declare_stmts(stmts);
                stmts.visit_with(&mut c);
            }
            Body::Expr(e) => e.visit_with(&mut c),
        }
        c.names
    }

    fn push(&mut self) {
        self.scopes.push((HashSet::new(), self.depth));
    }

    fn declare_pats<'a>(&mut self, pats: impl Iterator<Item = &'a Pat>) {
        let top = &mut self.scopes.last_mut().unwrap().0;
        for p in pats {
            let mut names = Vec::new();
            bound_names(p, &mut names);
            top.extend(names.into_iter().map(|id| id.sym.to_string()));
        }
    }

    /// A block's declarations are visible in all of it, also before their statement.
    fn declare_stmts(&mut self, stmts: &[Stmt]) {
        for s in stmts {
            match s {
                Stmt::Decl(d) if erased(d) => {}
                Stmt::Decl(Decl::Fn(d)) => {
                    self.scopes.last_mut().unwrap().0.insert(d.ident.sym.to_string());
                }
                Stmt::Decl(Decl::Var(v)) => self.declare_pats(v.decls.iter().map(|d| &d.name)),
                Stmt::Decl(Decl::Class(c)) => {
                    self.scopes.last_mut().unwrap().0.insert(c.ident.sym.to_string());
                }
                _ => {}
            }
        }
    }

    /// Visits a nested function that is not an arrow (its own `this`) whose parameters are
    /// `params` and whose body's declarations are `body`.
    fn nested<'a>(&mut self, params: impl Iterator<Item = &'a Pat>, body: Option<&[Stmt]>, visit: impl FnOnce(&mut Self)) {
        self.depth += 1;
        self.own_this += 1;
        self.push();
        self.declare_pats(params);
        if let Some(stmts) = body {
            self.declare_stmts(stmts);
        }
        visit(self);
        self.scopes.pop();
        self.own_this -= 1;
        self.depth -= 1;
    }

    /// `this` (or `super`) read here: the analysed function's when only arrows are between.
    fn this_used(&mut self) {
        if self.depth > 0 && self.own_this == 0 {
            self.names.insert("this".to_string());
        }
    }

    /// `new.target` or `super(...)` here: the analysed function's new target (`%nt`) when only
    /// arrows are between.
    fn new_target_used(&mut self) {
        if self.depth > 0 && self.own_this == 0 {
            self.names.insert("%nt".to_string());
        }
    }
}

impl Visit for Captures {
    fn visit_block_stmt(&mut self, n: &BlockStmt) {
        self.push();
        self.declare_stmts(&n.stmts);
        n.visit_children_with(self);
        self.scopes.pop();
    }

    fn visit_catch_clause(&mut self, n: &CatchClause) {
        self.push();
        self.declare_pats(n.param.iter());
        n.visit_children_with(self);
        self.scopes.pop();
    }

    fn visit_for_stmt(&mut self, n: &ForStmt) {
        self.push();
        if let Some(VarDeclOrExpr::VarDecl(v)) = &n.init {
            self.declare_pats(v.decls.iter().map(|d| &d.name));
        }
        n.visit_children_with(self);
        self.scopes.pop();
    }

    fn visit_function(&mut self, n: &Function) {
        // The body is not a `BlockStmt` node: its declarations are added here.
        self.nested(n.params.iter().map(|p| &p.pat), n.body.as_ref().map(|b| &b.stmts[..]), |c| n.visit_children_with(c));
    }

    fn visit_constructor(&mut self, n: &Constructor) {
        n.key.visit_with(self);
        let params: Vec<&Pat> = n.params.iter().filter_map(|p| if let ParamOrTsParamProp::Param(p) = p { Some(&p.pat) } else { None }).collect();
        self.nested(params.into_iter(), n.body.as_ref().map(|b| &b.stmts[..]), |c| {
            n.params.visit_with(c);
            n.body.visit_with(c);
        });
    }

    /// A field's key is evaluated where the class is; its initialiser in a function of its own.
    fn visit_class_prop(&mut self, n: &ClassProp) {
        n.key.visit_with(self);
        self.nested(core::iter::empty(), None, |c| n.value.visit_with(c));
    }

    /// A private field's initialiser too (its key is no expression).
    fn visit_private_prop(&mut self, n: &PrivateProp) {
        self.nested(core::iter::empty(), None, |c| n.value.visit_with(c));
    }

    fn visit_static_block(&mut self, n: &StaticBlock) {
        self.nested(core::iter::empty(), Some(&n.body.stmts), |c| n.body.stmts.visit_with(c));
    }

    fn visit_this_expr(&mut self, _: &ThisExpr) {
        self.this_used();
    }

    fn visit_super(&mut self, _: &Super) {
        self.this_used();
    }

    fn visit_meta_prop_expr(&mut self, n: &MetaPropExpr) {
        if n.kind == MetaPropKind::NewTarget {
            self.new_target_used();
        }
    }

    fn visit_call_expr(&mut self, n: &CallExpr) {
        if matches!(n.callee, Callee::Super(_)) {
            self.new_target_used();
        }
        n.visit_children_with(self);
    }

    fn visit_arrow_expr(&mut self, n: &ArrowExpr) {
        self.depth += 1;
        self.push();
        self.declare_pats(n.params.iter());
        if let ArrowFunctionBody::FunctionBody(b) = &*n.body {
            self.declare_stmts(&b.stmts);
        }
        n.visit_children_with(self);
        self.scopes.pop();
        self.depth -= 1;
    }

    fn visit_ident(&mut self, n: &Ident) {
        if self.depth == 0 {
            return;
        }
        let name = n.sym.as_str();
        for (names, depth) in self.scopes.iter().rev() {
            if names.contains(name) {
                if *depth == 0 {
                    self.names.insert(name.to_string());
                }
                return;
            }
        }
        self.names.insert(name.to_string());
    }
}

impl Compiler {
    pub(super) fn is_local_reg(&mut self, r: usize) -> bool {
        self.f().scopes.iter().flatten().any(|l| l.b == Binding::Reg(r) || l.b == Binding::Cell(r))
    }

    pub(super) fn resolve(&mut self, name: &str) -> Option<Resolved> {
        self.lookup(self.fns.len() - 1, name)
    }

    /// Resolves `name` for function `fi`, adding upvalues down the chain of enclosing functions.
    fn lookup(&mut self, fi: usize, name: &str) -> Option<Resolved> {
        for scope in self.fns[fi].scopes.iter().rev() {
            if let Some(l) = scope.iter().rev().find(|l| l.name == name) {
                return Some(match l.b {
                    Binding::Reg(r) => Resolved::Reg(r),
                    Binding::Cell(r) => Resolved::Cell(r),
                    Binding::Slot(s) => Resolved::Slot(s),
                });
            }
        }
        if fi == 0 {
            return None;
        }
        if let Some(i) = self.fns[fi].upvals.iter().position(|(n, _, _)| n == name) {
            return Some(Resolved::Up(i));
        }
        let (from_reg, index) = match self.lookup(fi - 1, name)? {
            Resolved::Slot(s) => return Some(Resolved::Slot(s)),
            Resolved::Cell(r) => (true, r),
            Resolved::Up(i) => (false, i),
            // `Captures` decides this before the function is compiled; they must agree.
            Resolved::Reg(_) => panic!("tsun: internal error: captured local `{name}` is not a cell"),
        };
        let ups = &mut self.fns[fi].upvals;
        ups.push((name.to_string(), from_reg, index));
        Some(Resolved::Up(ups.len() - 1))
    }

    pub(super) fn load_var(&mut self, dst: usize, loc: Resolved) -> R<()> {
        match loc {
            Resolved::Reg(r) => self.mov(dst, r),
            Resolved::Cell(r) => {
                self.emit(enc_abc(Op::GetCell, dst as u32, r as u32, 0));
            }
            Resolved::Slot(s) => {
                let s = self.bx(s, "more than 65536 module-level bindings")?;
                self.emit(enc_abx(Op::GetMod, dst as u32, s));
            }
            Resolved::Up(i) => {
                let i = self.field8(i, "more than 255 captured variables")?;
                self.emit(enc_abc(Op::GetUp, dst as u32, i, 0));
            }
        }
        Ok(())
    }

    pub(super) fn store_var(&mut self, loc: Resolved, src: usize) -> R<()> {
        match loc {
            Resolved::Reg(r) => self.mov(r, src),
            Resolved::Cell(r) => {
                self.emit(enc_abc(Op::SetCell, r as u32, src as u32, 0));
            }
            Resolved::Slot(s) => {
                let s = self.bx(s, "more than 65536 module-level bindings")?;
                self.emit(enc_abx(Op::SetMod, src as u32, s));
            }
            Resolved::Up(i) => {
                let i = self.field8(i, "more than 255 captured variables")?;
                self.emit(enc_abc(Op::SetUp, src as u32, i, 0));
            }
        }
        Ok(())
    }

    /// Declares `name` in the innermost scope (`kind` is `Let`, `Const` or `Function`).
    /// `typed_fn`: the binding is a function with a typed signature.
    pub(super) fn declare(&mut self, name: &str, ty: Ty, kind: Kind, typed_fn: bool, span: Span) -> R<Binding> {
        self.declare_from(name, ty, None, kind, typed_fn, span)
    }

    /// `declare`, of a binding whose type is the table's entry `from` (`table`).
    pub(super) fn declare_from(&mut self, name: &str, ty: Ty, from: Option<BytePos>, kind: Kind, typed_fn: bool, span: Span) -> R<Binding> {
        self.check_redeclare(name, ty, from, kind, typed_fn, span)?;
        let f = self.f();
        let b = if f.is_main() && f.scopes.len() == 1 {
            self.slots.push(name.to_string());
            let slot = self.slots.len() - 1;
            // A typed slot starts as a zero of its type (`tsundere_core::SlotTy`).
            match ty {
                Ty::F64 => _ = self.slot_types.insert(slot, tsundere_core::SlotTy::F64),
                Ty::I32 => _ = self.slot_types.insert(slot, tsundere_core::SlotTy::I32),
                Ty::Dyn => {}
            }
            Binding::Slot(slot)
        } else {
            let r = self.alloc(1, span)?;
            if self.f().captured.contains(name) {
                self.emit(enc_abc(Op::NewCell, r as u32, cell_ty(ty), 0));
                Binding::Cell(r)
            } else {
                Binding::Reg(r)
            }
        };
        // A typed cell or slot holds a value of its type from the start: an inner function can
        // read it before the declaration has run (where JS would throw).
        if ty != Ty::Dyn && !matches!(b, Binding::Reg(_)) {
            let t = self.alloc(1, span)?;
            self.load_val(t, zero(ty))?;
            let loc = match b {
                Binding::Cell(r) => Resolved::Cell(r),
                Binding::Slot(s) => Resolved::Slot(s),
                Binding::Reg(_) => unreachable!(),
            };
            self.store_var(loc, t)?;
            self.release(t);
        }
        let ready = !matches!(kind, Kind::Let | Kind::Const);
        self.f().scopes.last_mut().unwrap().push(Local { name: name.to_string(), b, ty, ready, kind, from, pred: Default::default(), inf: Default::default(), class_of: None });
        Ok(b)
    }

    /// A second declaration of `name` in the innermost scope is an error, as in JS (strict, a
    /// module): a `let` / `const`, a parameter, a catch binding or a function in a block or at
    /// module level is declared once. The one exception is a function body's top level, where a
    /// function declaration may follow a parameter, a `var` or another function declaration; the
    /// later wins everywhere, also for the earlier one's initialiser, which with a typed binding
    /// involved would be an unchecked write: rejected too.
    fn check_redeclare(&mut self, name: &str, ty: Ty, from: Option<BytePos>, kind: Kind, typed_fn: bool, span: Span) -> R<()> {
        let f = self.fns.last().unwrap();
        let Some(old) = f.scopes.last().unwrap().iter().find(|l| l.name == name && l.kind != Kind::Global) else {
            return Ok(());
        };
        let fn_top = !f.is_main() && f.scopes.len() == 1;
        let typed = typed_fn || ty != Ty::Dyn || old.ty != Ty::Dyn || self.is_typed_fn(old.b);
        if fn_top && kind == Kind::Function && matches!(old.kind, Kind::Function | Kind::Param | Kind::Var) && !typed {
            return Ok(());
        }
        let msg = format!("`{name}` is declared twice in one scope");
        if fn_top && kind == Kind::Function && matches!(old.kind, Kind::Function | Kind::Param | Kind::Var) {
            // Allowed but for the types: the entries of both declarations are to blame. (A typed
            // function is not declared here: in a function, one is an error of its own and is
            // declared untyped, `stmt::declarations`.)
            let mut blame: Vec<BytePos> = from.into_iter().chain(old.from).collect();
            if let Binding::Slot(s) = old.b {
                blame.extend(self.blame_fn(s));
            }
            return Err(self.type_error(span, &msg, blame));
        }
        Err(self.err(span, &msg))
    }

    /// A parameter arrives as a value in its register; a captured one is moved into a cell.
    /// `from`: the table's entry its type came from.
    pub(super) fn declare_param(&mut self, name: &str, ty: Ty, from: Option<BytePos>, span: Span) -> R<()> {
        self.check_redeclare(name, ty, from, Kind::Param, false, span)?;
        let r = self.alloc(1, span)?;
        let b = if self.f().captured.contains(name) { Binding::Cell(r) } else { Binding::Reg(r) };
        self.f().scopes.last_mut().unwrap().push(Local { name: name.to_string(), b, ty, ready: true, kind: Kind::Param, from, pred: Default::default(), inf: Default::default(), class_of: None });
        Ok(())
    }

    /// Moves the captured parameters into their cells. After all of them are declared: the
    /// scratch register must be above the last parameter, not on top of the next one.
    pub(super) fn box_params(&mut self, span: Span) -> R<()> {
        let cells: Vec<(usize, Ty)> = self.f().scopes[0]
            .iter()
            .filter_map(|l| match l.b {
                Binding::Cell(r) => Some((r, l.ty)),
                _ => None,
            })
            .collect();
        for (r, ty) in cells {
            self.fresh_cell(r, ty, span)?;
        }
        Ok(())
    }

    /// Replaces the value in `r` by a new cell holding it, for a variable of type `ty`.
    pub(super) fn fresh_cell(&mut self, r: usize, ty: Ty, span: Span) -> R<()> {
        let t = self.alloc(1, span)?;
        self.emit(enc_abc(Op::NewCell, t as u32, cell_ty(ty), 0));
        self.emit(enc_abc(Op::SetCell, t as u32, r as u32, 0));
        self.mov(r, t);
        self.release(t);
        Ok(())
    }

    /// Replaces the cell in `r` (a variable of type `ty`) by a new cell holding the same value:
    /// closures that captured the old one keep it.
    pub(super) fn copy_cell(&mut self, r: usize, ty: Ty, span: Span) -> R<()> {
        let t = self.alloc(2, span)?;
        self.emit(enc_abc(Op::NewCell, t as u32, cell_ty(ty), 0));
        self.emit(enc_abc(Op::GetCell, (t + 1) as u32, r as u32, 0));
        self.emit(enc_abc(Op::SetCell, t as u32, (t + 1) as u32, 0));
        self.mov(r, t);
        self.release(t);
        Ok(())
    }

    /// The binding `name` refers to from the function being compiled, and whether it is that
    /// function's own. Unlike `resolve`, adds no upvalue.
    pub(super) fn find(&self, name: &str) -> Option<(&Local, bool)> {
        let last = self.fns.len() - 1;
        for (fi, f) in self.fns.iter().enumerate().rev() {
            for scope in f.scopes.iter().rev() {
                if let Some(l) = scope.iter().rev().find(|l| l.name == name) {
                    return Some((l, fi == last));
                }
            }
        }
        None
    }

    pub(super) fn is_typed_fn(&self, b: Binding) -> bool {
        matches!(b, Binding::Slot(s) if self.sigs.contains_key(&s))
    }

    /// The declared type of the variable `name` (`Dyn` for anything else, a typed function too).
    pub(super) fn var_ty(&self, name: &str) -> Ty {
        match self.find(name) {
            Some((l, _)) if !self.is_typed_fn(l.b) => l.ty,
            _ => Ty::Dyn,
        }
    }

    /// Checks a use of the name `name`: a typed local is not used before its declaration has run
    /// (its register holds garbage until then), a typed function only by a direct call. An
    /// untyped local used early passes: the use compiles to a throw (`in_tdz`).
    pub(super) fn check_use(&mut self, name: &str, span: Span) -> R<()> {
        let Some((l, own)) = self.find(name) else { return Ok(()) };
        let (early, typed_fn) = (own && !l.ready && l.ty != Ty::Dyn, self.is_typed_fn(l.b));
        let (from, b) = (l.from, l.b);
        if early {
            self.type_note(span, &format!("`{name}` is used before its declaration"), from.into_iter().collect())?;
        }
        if typed_fn {
            let Binding::Slot(s) = b else { unreachable!("a typed function is a slot") };
            let blame = self.blame_fn(s);
            let msg = format!("`{name}` has typed parameters or a typed result: it can only be called directly by name");
            self.type_note(span, &msg, blame)?;
        }
        Ok(())
    }

    /// Whether a use of `name` here is in its temporal dead zone: a binding of this function
    /// whose declaration has not been compiled yet, so has not run (see "The temporal dead
    /// zone"). The use compiles to `throw_tdz`.
    pub(super) fn in_tdz(&self, name: &str) -> bool {
        matches!(self.find(name), Some((l, true)) if !l.ready)
    }

    /// Checks that the binding `name` may be assigned: a `const` may not, nor the globals `NaN`
    /// and `Infinity`, which JS makes read-only (a TypeError there, as for a `const`); `eval` is
    /// no assignment target in strict code (an early error, ECMA-262 13.15.1).
    pub(super) fn check_assign(&self, name: &str, span: Span) -> R<()> {
        if name == "eval" {
            return Err(self.err(span, "Unexpected eval or arguments in strict mode"));
        }
        if let Some((l, _)) = self.find(name) {
            if l.kind == Kind::Const {
                return Err(self.err(span, &format!("`{name}` is a constant: it cannot be assigned")));
            }
            if l.kind == Kind::Global && matches!(name, "NaN" | "Infinity") {
                return Err(self.err(span, &format!("`{name}` is read-only: it cannot be assigned")));
            }
        }
        Ok(())
    }

    /// The binding `name`, the innermost one of the function being compiled, has an inferred type
    /// (`numeric`: is dynamic but always a number).
    pub(super) fn set_inferred(&mut self, name: &str, numeric: bool) {
        if let Some(l) = self.f().scopes.iter_mut().rev().find_map(|s| s.iter_mut().rev().find(|l| l.name == name)) {
            if numeric {
                l.inf.numeric = true;
            } else {
                l.inf.inferred = true;
            }
        }
    }

    /// The binding `name`, the innermost one of the function being compiled, is a typed field
    /// a bundler wrote out (`Inf::stored`).
    pub(super) fn set_stored(&mut self, name: &str) {
        if let Some(l) = self.f().scopes.iter_mut().rev().find_map(|s| s.iter_mut().rev().find(|l| l.name == name)) {
            l.inf.stored = true;
        }
    }

    /// Gives the binding `name`, the innermost one of the function being compiled, the range of its
    /// values (`typed::range_of`).
    pub(super) fn set_range(&mut self, name: &str, range: Option<(i64, i64)>) {
        if let Some(l) = self.f().scopes.iter_mut().rev().find_map(|s| s.iter_mut().rev().find(|l| l.name == name)) {
            l.inf.range = range;
        }
    }

    /// Notes the module's constants of a number (`ModConst`), once its declarations are made and
    /// their types inferred: `stmts` are the module's statements.
    pub(super) fn note_module_consts(&mut self, stmts: &[&Stmt]) {
        // Some statement before may run code.
        let mut ran = false;
        for s in stmts {
            if let Stmt::Decl(Decl::Var(v)) = s
                && v.kind == VarDeclKind::Const
                && !v.declare
            {
                let mut ran_here = ran;
                for d in &v.decls {
                    if let (Pat::Ident(id), Some(init)) = (&d.name, &d.init)
                        && let Some(n) = super::expr::const_num(init)
                        && let Some((l, true)) = self.find(id.id.sym.as_str())
                        && let Binding::Slot(slot) = l.b
                        && l.kind == Kind::Const
                    {
                        // An `i32` slot holds an int32: a declaration of another number is an
                        // error, or converted, and is not folded.
                        let n = match l.ty {
                            Ty::I32 => super::typed::int_lit(n).map(f64::from),
                            _ => Some(n),
                        };
                        if let Some(n) = n {
                            self.mod_consts.insert(slot, ModConst { n, early: !ran_here });
                        }
                    }
                    ran_here |= !(matches!(d.name, Pat::Ident(_)) && d.init.as_deref().is_none_or(super::structs::prepare::inert_expr));
                }
            }
            ran |= !quiet(s);
        }
    }

    /// The number a read of `e` gives when `e` names a module constant of a number (`ModConst`)
    /// whose declaration has run where the read can run (see "The temporal dead zone"), and the
    /// constant's type (its slot holds `slot_value(n, ty)`).
    pub(super) fn module_const(&self, e: &Expr) -> Option<(f64, Ty)> {
        let Expr::Ident(id) = super::expr::unparen(e) else { return None };
        let (l, own) = self.find(id.sym.as_str())?;
        let Binding::Slot(slot) = l.b else { return None };
        if l.kind != Kind::Const {
            return None;
        }
        let c = self.mod_consts.get(&slot)?;
        // The module's own code by the textual order; a function also where nothing runs first.
        (l.ready || (c.early && !own)).then_some((c.n, l.ty))
    }

    /// The declaration of `name` has run.
    pub(super) fn set_ready(&mut self, name: &str) {
        for scope in self.f().scopes.iter_mut().rev() {
            if let Some(l) = scope.iter_mut().rev().find(|l| l.name == name) {
                l.ready = true;
                return;
            }
        }
    }
}
