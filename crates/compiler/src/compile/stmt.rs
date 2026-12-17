//! Functions, blocks and statements: a function's frame and its proto, the order in which a
//! block is compiled (`body`), control flow. A loop tests at the bottom (`loop_`).
//!
//! `break` and `continue` find their target on two stacks (`FnCtx::breaks` / `continues`): a
//! loop is on both, a `switch` and a labelled statement on `breaks` only, and a label names a
//! target (`labels`). A `switch` cannot jump past a declaration: `switch` rejects one directly in
//! a `case` clause, which keeps the textual-order rule of `scope`, "The temporal dead zone".
//!
//! A module-level function with typed parameters or result trusts its arguments, so it is only
//! called directly by name with exactly its parameters, never used as a value, and every path of
//! it returns. Enforced here (`function`: every path returns), in `expr` (`call` checks the
//! arguments) and in `scope` (`check_use` rejects any other use of the name). Any other function
//! (a method, an arrow, a function expression, a function declared in a function) is called as a
//! value: its typed parameters are gates at its entry and its proto carries no signature
//! (`objects::gated`, `params`).
//!
//! Before a function's body is compiled its locals' types are inferred (`infer`), and the stubs of
//! the converting reads a statement makes are placed after its code (`convert::flush_stubs`).

use tsundere_core::opcode::{self, Aux, Layout, Op, enc_abc};
use tsundere_core::{Handler, Proto, Value};
use swc_common::{BytePos, Span, Spanned};
use swc_ecma_ast::*;

use super::expr::unparen;
use super::scope::{Binding, Captures, Kind, Resolved};
use super::typed::{Sig, Ty};
use super::{Body, Compiler, FnCtx, FnKind, R};

/// A function trusts its typed parameters, so only one whose every call is checked may declare
/// them: a module-level declaration, called by name.


/// A declaration TypeScript erases, which creates nothing at run time: a type, an ambient
/// declaration (`declare function f64(x: number): number;`, `declare const print: ...`: it states
/// that the binding exists elsewhere) or an overload signature (a function without a body). It
/// declares no binding either, so it shadows nothing (a gate or a builtin keeps its meaning).
pub(super) fn erased(d: &Decl) -> bool {
    match d {
        Decl::Fn(f) => f.declare || f.function.body.is_none(),
        Decl::Var(v) => v.declare,
        Decl::Class(c) => c.declare,
        Decl::TsInterface(_) | Decl::TsTypeAlias(_) => true,
        Decl::TsEnum(e) => e.declare,
        Decl::TsModule(m) => m.declare,
        Decl::Using(_) => false,
    }
}

/// Whether running the function's code can reach its end: its last instruction goes on to the
/// next, or a jump or a handler goes there. Code that cannot needs no implicit return (and a
/// typed function, which returns on every path, has none to be checked).
pub(super) fn end_reachable(code: &[u32], handlers: &[Handler]) -> bool {
    let n = code.len();
    let mut last = None;
    let mut pc = 0;
    while pc < n {
        let op = opcode::op_of(code[pc]);
        let form = opcode::form(op);
        let target = if form.layout == Layout::J {
            Some(pc as i64 + 1 + opcode::sj(code[pc]) as i64)
        } else if form.aux == Aux::Jump {
            Some(pc as i64 + 2 + code[pc + 1] as i32 as i64)
        } else if form.aux.has_miss() {
            // A guard's miss (a typed field's, `NewStruct`'s, an inlined body's).
            Some((pc + opcode::len(op)) as i64 + code[pc + opcode::len(op) - 1] as i32 as i64)
        } else {
            None
        };
        if target == Some(n as i64) {
            return true;
        }
        last = Some(op);
        pc += opcode::len(op);
    }
    handlers.iter().any(|h| h.target as usize == n) || !matches!(last, Some(Op::Ret | Op::RetUndef | Op::Throw | Op::Jmp))
}

/// The positions a stack can ask for: those of statements with an instruction that can raise
/// or call (`opcode::quiet`), the frames of a stack being at those. A statement without one takes
/// the position of the one before, which no stack asks for its instructions either; one at the
/// end that made no code has none.
fn loud_positions<T: Copy>(code: &[u32], positions: &[(u32, T)]) -> Vec<(u32, T)> {
    let mut loud = Vec::with_capacity(positions.len());
    for (i, &(pc, offset)) in positions.iter().enumerate() {
        let end = positions.get(i + 1).map_or(code.len(), |p| p.0 as usize);
        let mut at = pc as usize;
        while at < end {
            let op = opcode::op_of(code[at]);
            if !opcode::quiet(op) {
                loud.push((pc, offset));
                break;
            }
            at += opcode::len(op);
        }
    }
    loud
}

/// Whether running `s` never reaches its end: it returns or throws on every path
/// (conservatively: a loop never does).
fn always_returns(s: &Stmt) -> bool {
    let all = |stmts: &[Stmt]| stmts.iter().any(always_returns);
    match s {
        Stmt::Return(_) | Stmt::Throw(_) => true,
        Stmt::Block(b) => all(&b.stmts),
        Stmt::If(i) => always_returns(&i.cons) && i.alt.as_deref().is_some_and(always_returns),
        // The block and the catch clause both end, or the finalizer does.
        Stmt::Try(t) => {
            t.finalizer.as_ref().is_some_and(|f| all(&f.stmts))
                || (all(&t.block.stmts) && t.handler.as_ref().is_none_or(|h| all(&h.body.stmts)))
        }
        _ => false,
    }
}

impl Compiler {
    // -----------------------------------------------------------------------------------------
    // Functions and blocks

    /// `sig`: the declared types, for a module-level function declaration (see `body`).
    pub(super) fn function(&mut self, name: &str, kind: FnKind, params: &[Pat], body: Body, span: Span, sig: Option<&Sig>) -> R<usize> {
        if let Some((params, stmts, length)) = super::params::with_arguments(kind, params, &body, span) {
            self.next_gated = false;
            if let Some(sig) = sig.filter(|s| s.typed()) {
                self.type_note(span, "a function with typed parameters or result cannot use `arguments`", sig.keys())?;
            }
            self.arguments_length = Some(length);
            return self.function(name, kind, &params, Body::Block(&stmts), span, None);
        }
        self.open_function(name, kind, params, body, span, sig)?;
        self.finish_fn(span)
    }

    /// `function` up to its proto: the function's context pushed and its body compiled into it
    /// (a function that reads `arguments` is `function`'s to rewrite first). What `finish_fn` makes
    /// a proto of, or `inline` a body to put in its callers.
    pub(super) fn open_function(&mut self, name: &str, kind: FnKind, params: &[Pat], body: Body, span: Span, sig: Option<&Sig>) -> R<()> {
        let mut f = FnCtx::new(name, kind, span);
        // A generator function is no constructor, nor is an async one; the frame of either is a
        // generator's (`GenStart`, `AsyncStart`).
        f.generator = core::mem::take(&mut self.next_generator);
        f.asynk = core::mem::take(&mut self.next_async);
        if f.generator || f.asynk {
            use tsundere_core::func::{ASYNC, GENERATOR};
            f.flags = (if f.generator { GENERATOR } else { 0 }) | (if f.asynk { ASYNC } else { 0 });
        }
        f.scopes.push(Vec::new());
        f.nparams = params.len();
        f.captured = Captures::of(params, &body);
        f.ret = sig.map_or(Ty::Dyn, |s| s.ret);
        // A function called as a value checks its parameters at its entry: no trusted signature.
        f.gated = core::mem::take(&mut self.next_gated);
        f.sig = sig.filter(|s| s.typed() && !f.gated).cloned();
        // Falling off the end returns `undefined`, which is not a typed value (an arrow's expression
        // body returns its value).
        if f.ret != Ty::Dyn && !matches!(&body, Body::Expr(_)) && !matches!(&body, Body::Block(stmts) if stmts.iter().any(always_returns)) {
            let ret = f.ret.name();
            let blame = sig.and_then(|s| s.ret_key).into_iter().collect();
            self.type_note(span, &format!("`{name}` returns {ret} but can reach its end without a `return`"), blame)?;
            f.ret = Ty::Dyn;
        }
        self.fns.push(f);
        // `this` (register 0) and what the function gets before its parameters (`objects`); the
        // parameters, whose defaults run after the prologue (`fn_prologue`, from `params`).
        self.declare_this(&body, span)?;
        self.params(params, sig, span)?;
        // The types of its locals that declare none (`infer`), before its body is compiled.
        self.infer_locals(&body)?;
        // The module's constants it reads again and again, read once (`hoist`).
        self.hoist_module_consts(&body, span)?;
        // The `length` of a function rewritten for `arguments` is its own parameters'.
        if let Some(length) = self.arguments_length.take() {
            self.f().length = length;
        }
        // The call ends here with the generator object (an async function's promise, an async
        // generator's object: `AsyncStart`, C = 1); the body runs when it is resumed.
        if self.f().generator || self.f().asynk {
            let live = self.mark();
            let op = if self.f().asynk { Op::AsyncStart } else { Op::GenStart };
            let generator = self.f().asynk && self.f().generator;
            self.emit(enc_abc(op, 0, live as u32, generator as u32));
        }
        match body {
            Body::Block(stmts) => self.body(stmts)?,
            // An arrow's body: no generator, no `try` around it. Its one statement; a typed result
            // is held to its type.
            Body::Expr(e) => {
                self.position(e.span().lo);
                let ret = self.f().ret;
                if ret != Ty::Dyn {
                    let m = self.mark();
                    let blame: Vec<_> = sig.and_then(|s| s.ret_key).into_iter().collect();
                    let r = self.texpr_any(e, ret, "the result", &blame)?;
                    self.ret(r);
                    self.release(m);
                } else {
                    self.ret_expr(e, span)?
                }
            }
        }
        Ok(())
    }

    /// `return e` outside every `try` (no `finally` to run, no loop's iterator to close), where
    /// nothing comes between the value and the return (not an async generator's, which awaits
    /// it; no typed result to check): a conditional returns from each branch, with no jump over
    /// the second, and `undefined` is `RetUndef`. Each branch has its position (`position`).
    pub(super) fn ret_expr(&mut self, e: &Expr, span: Span) -> R<()> {
        match unparen(e) {
            Expr::Cond(c) => {
                let jf = self.cond(&c.test, false)?;
                self.position(c.cons.span().lo);
                self.ret_expr(&c.cons, span)?;
                let here = self.here();
                self.patch_all(jf, here)?;
                self.position(c.alt.span().lo);
                self.ret_expr(&c.alt, span)
            }
            e if self.const_prim(e) == Some(Value::UNDEFINED) => self.ret_undef(span),
            e => {
                let m = self.mark();
                let r = self.result_any(e)?;
                let dense = self.dense_result();
                self.dense_store(r, dense);
                self.ret(r);
                self.release(m);
                Ok(())
            }
        }
    }

    /// `expr_any` of what the function returns: a literal of the type its result is declared with
    /// made in that type's layout (`objects::object_lit_in`).
    fn result_any(&mut self, e: &Expr) -> R<usize> {
        match self.result_literal(e) {
            Some((o, place)) => {
                let t = self.alloc(1, o.span)?;
                self.object_lit_in(o, t, Some(place))?;
                Ok(t)
            }
            None => self.expr_any(e),
        }
    }

    pub(super) fn ret(&mut self, r: usize) {
        // A derived constructor returns `this` for undefined, and checks it (`class`): the
        // check is [[Construct]]'s, after the body, so no `try` of the body covers it.
        let derived = self.ctor_returns_checked();
        let open = if derived { self.suspend_ranges() } else { Vec::new() };
        self.ctor_ret(r);
        let pos = self.emit(enc_abc(Op::Ret, r as u32, 0, 0));
        self.f().rets.push(pos);
        if derived {
            self.resume_ranges(open);
        }
    }

    /// `return undefined`: `RetUndef`, or in a derived constructor (which returns `this` for
    /// undefined, after its check) the value in a register, through `ret`.
    pub(super) fn ret_undef(&mut self, span: Span) -> R<()> {
        if self.ctor_returns_checked() {
            let m = self.mark();
            let t = self.alloc(1, span)?;
            self.emit(enc_abc(Op::LoadPrim, t as u32, 0, 0));
            self.ret(t);
            self.release(m);
        } else {
            let pos = self.emit(enc_abc(Op::RetUndef, 0, 0, 0));
            self.f().rets.push(pos);
        }
        Ok(())
    }

    /// Emits the implicit `return undefined` where the code can reach its end, fixes up the
    /// returns and registers the proto.
    pub(super) fn finish_fn(&mut self, span: Span) -> R<usize> {
        // Converting reads outside a statement (none: an inferred variable is a statement's).
        self.flush_stubs(0, span.lo)?;
        let f = self.fns.last().unwrap();
        if end_reachable(&f.code, &f.handlers) {
            self.ret_undef(span)?;
        }
        // A closure's header counts its upvalues in a byte (and indexes them in a B field).
        let f = self.fns.last().unwrap();
        if f.upvals.len() > u8::MAX as usize {
            return Err(self.too_large("more than 255 captured variables"));
        }
        let mut upvals = Vec::new();
        for (_, from_reg, index) in &f.upvals {
            upvals.push((*from_reg, self.field8(*index, "more than 255 captured variables")? as u8));
        }
        let f = self.fns.pop().unwrap();
        let mut code = f.code;
        for pos in f.rets {
            code[pos] |= (f.max as u32) << 16;
        }
        // Each place as its source, line and column (the source map's lookups, for the statements
        // a stack can name only). A place in no file takes the position before it.
        let positions = loud_positions(&code, &f.positions)
            .into_iter()
            .filter_map(|(pc, at)| self.locator.locate(at).map(|(source, line, col)| tsundere_core::Pos { pc, source, line, col }))
            .collect();
        // SAFETY: this compiler's output: operands in range, the frame rules kept, the constants
        // owned (each string constant was made for this table).
        let (length, rest) = (f.length as u8, f.rest);
        let mut proto = unsafe { Proto::new(f.name, code, f.k, f.nparams as u8, f.max as u8, upvals, f.handlers).with_params(length, rest) };
        // The function's own place, which its real name is found by: not the made-up ones (`main`,
        // a class's field initialisers).
        let start = if matches!(f.kind, FnKind::Main) || f.synthetic { BytePos::DUMMY } else { f.span.lo };
        self.debug.push((start, positions));
        proto.arrays = f.arrays;
        // The declared kinds, by instruction; one each (a later one of the same place wins).
        let mut hints: Vec<(u32, u8)> = f.hints.iter().map(|&(pc, k)| (pc as u32, k)).collect();
        hints.sort_by_key(|h| h.0);
        hints.reverse();
        hints.dedup_by_key(|h| h.0);
        hints.reverse();
        hints.retain(|h| (h.0 as usize) < proto.code.len());
        proto.hints = hints.into_boxed_slice();
        if let Some(sig) = &f.sig {
            proto = proto.with_sig(sig.to_vm());
        }
        self.protos.push(proto);
        let p = self.protos.last_mut().unwrap();
        (p.flags, p.inst_slots) = (f.flags, f.inst_slots);
        let index = self.protos.len() - 1;
        self.struct_fixups.extend(f.struct_fixups.into_iter().map(|(pc, class)| (index, pc, class)));
        self.inline.fixups.extend(f.inline_fixups.into_iter().map(|(pc, callee)| (index, pc, callee)));
        Ok(index)
    }

    /// The statements of a scope that is already open: declarations first (so that functions see
    /// what follows them), hoisted functions, then the statements.
    pub(super) fn body(&mut self, stmts: &[Stmt]) -> R<()> {
        let module = self.f().is_main() && self.f().scopes.len() == 1;
        self.declarations(stmts)?;
        for (i, s) in stmts.iter().enumerate() {
            // Which of the module's statements runs (`structs`: a helper's call is folded only
            // where the helper has been made).
            if module {
                self.structs.top = Some((i, false));
            }
            self.stmt(s)?;
        }
        Ok(())
    }

    /// What `body` does before the statements run: the scope's declarations, and its function
    /// declarations made (they are hoisted). `switch` does this for all its clauses at once.
    pub(super) fn declarations<'s>(&mut self, stmts: impl IntoIterator<Item = &'s Stmt> + Clone) -> R<()> {
        let module = self.f().is_main() && self.f().scopes.len() == 1;
        if self.f().scopes.len() == 1 {
            let all: Vec<Stmt> = stmts.clone().into_iter().cloned().collect();
            self.hoist_vars(&all)?;
        }
        for s in stmts.clone() {
            match s {
                Stmt::Decl(d) if erased(d) => {}
                Stmt::Decl(Decl::Fn(d)) => {
                    let params: Vec<Pat> = d.function.params.iter().map(|p| p.pat.clone()).collect();
                    let sig = self.sig_of(&params, d.function.return_type.as_deref(), d.function.span.lo);
                    // A function declared in a function is called as a value: gated (below).
                    let typed = sig.typed() && module;
                    // A gate a bundler's table names is an untyped function: its slot is known.
                    let gate = if module && !typed { self.table_gate(&d.function) } else { None };
                    let pred = self.fn_pred(&d.function);
                    let declared = self.declare(d.ident.sym.as_str(), Ty::Dyn, Kind::Function, typed, d.ident.span)?;
                    self.set_pred(d.ident.sym.as_str(), pred);
                    if let Binding::Slot(slot) = declared {
                        if typed {
                            self.sigs.insert(slot, sig);
                        }
                        if let Some(t) = gate {
                            self.gates.insert(slot, t);
                        }
                    }
                }
                Stmt::Decl(Decl::Var(v)) => self.declare_vars(v)?,
                // A class binding is a `let`: in its dead zone until the declaration runs.
                Stmt::Decl(Decl::Class(c)) => {
                    self.declare(c.ident.sym.as_str(), Ty::Dyn, Kind::Let, false, c.ident.span)?;
                    let p = self.class_pred(&c.class);
                    self.set_pred(c.ident.sym.as_str(), p);
                }
                _ => {}
            }
        }
        if module {
            let all: Vec<&Stmt> = stmts.clone().into_iter().collect();
            if self.infers() {
                self.structs.module_written = Some(super::infer::module_writes(all.iter().copied()));
                self.infer_module_consts(&all);
            }
            // After the inference: a constant's value is as its type holds it.
            self.note_module_consts(&all);
        }
        for s in stmts {
            if let Stmt::Decl(d @ Decl::Fn(f)) = s
                && !erased(d)
            {
                let name = f.ident.sym.as_str();
                let params: Vec<Pat> = f.function.params.iter().map(|p| p.pat.clone()).collect();
                let Some(body) = &f.function.body else { unreachable!("erased") };
                // A module-level function declaration is made before any statement runs.
                if module {
                    self.structs.top = Some((0, true));
                }
                let span = f.function.span;
                let mut sig = match self.resolve(name) {
                    Some(Resolved::Slot(s)) => self.sigs.get(&s).cloned(),
                    // In a function: its typed parameters are gates at its entry (`objects::gated`).
                    _ => {
                        let s = self.sig_of(&params, f.function.return_type.as_deref(), span.lo);
                        self.gated(s, f.function.is_generator || f.function.is_async, span)?
                    }
                };
                if (f.function.is_generator || f.function.is_async)
                    && let Some(s) = sig.take_if(|s| s.typed())
                {
                    self.type_note(span, "a generator or async function cannot have typed parameters or a typed result", s.keys())?;
                }
                self.next_generator = f.function.is_generator;
                self.next_async = f.function.is_async;
                let proto = self.function(name, FnKind::Function, &params, Body::Block(&body.stmts), span, sig.as_ref())?;
                // The slot of a typed function holds its closure and nothing else.
                if let (Some(sig), Some(Resolved::Slot(slot))) = (&sig, self.resolve(name))
                    && sig.typed()
                {
                    let index = u16::try_from(proto).map_err(|_| self.too_large("more than 65536 functions in the module"))?;
                    self.slot_types.insert(slot, tsundere_core::SlotTy::Fn(index));
                }
                match self.resolve(name) {
                    Some(Resolved::Reg(r)) => self.closure(r, proto)?,
                    Some(loc) => {
                        let m = self.mark();
                        let t = self.alloc(1, f.ident.span)?;
                        self.closure(t, proto)?;
                        self.store_var(loc, t)?;
                        self.release(m);
                    }
                    None => unreachable!(),
                }
            }
        }
        Ok(())
    }

    pub(super) fn scoped(&mut self, stmts: &[Stmt]) -> R<()> {
        let m = self.mark();
        self.f().scopes.push(Vec::new());
        self.body(stmts)?;
        self.f().scopes.pop();
        self.release(m);
        Ok(())
    }

    pub(super) fn declare_vars(&mut self, v: &VarDecl) -> R<()> {
        let kind = match v.kind {
            VarDeclKind::Let => Kind::Let,
            VarDeclKind::Const => Kind::Const,
            // Declared for the whole function (`hoist_vars`).
            VarDeclKind::Var => return Ok(()),
        };
        for d in &v.decls {
            match &d.name {
                Pat::Ident(id) => {
                    let (ty, from) = self.binding_ty(id);
                    // A typed field a bundler wrote out as a local: its field's type, a write
                    // converted (`typed::stored_to`); with no initialiser it starts as NaN.
                    let stored = if ty == Ty::Dyn { self.field_local(id) } else { None };
                    let (ty, from) = stored.map_or((ty, from), |(t, at)| (t, Some(at)));
                    if ty != Ty::Dyn && d.init.is_none() && stored.is_none() {
                        let msg = format!("`{}` is {}: it needs an initialiser", id.id.sym, ty.name());
                        self.type_note(id.span(), &msg, from.into_iter().collect())?;
                    }
                    // A type the inference decided (`infer`) where none is declared.
                    let inferred = if ty == Ty::Dyn { self.f().inferred.get(&(id as *const BindingIdent as usize)).copied() } else { None };
                    let ty = inferred.map_or(ty, |d| d.ty);
                    self.declare_from(id.id.sym.as_str(), ty, from, kind, false, id.span())?;
                    if stored.is_some() {
                        self.set_stored(id.id.sym.as_str());
                    }
                    match inferred {
                        Some(d) if d.numeric => self.set_inferred(id.id.sym.as_str(), true),
                        Some(_) => {
                            self.set_inferred(id.id.sym.as_str(), false);
                            self.structs.inferred += 1;
                        }
                        None => {}
                    }
                    let pred = self.binding_pred(&id.id, id.type_ann.as_deref(), d.init.as_deref(), true);
                    self.set_pred(id.id.sym.as_str(), pred);
                }
                other => self.declare_pattern(other, kind)?,
            }
        }
        Ok(())
    }

    // -----------------------------------------------------------------------------------------
    // Statements

    /// A statement of a block (`body`). Its temporaries are released when it ends: the watermark
    /// is back where it was (checked in a debug build; the block's own locals were allocated
    /// before its first statement).
    pub(super) fn stmt(&mut self, s: &Stmt) -> R<()> {
        let before = self.mark();
        let stubs = self.f().stubs.len();
        self.position(s.span().lo);
        self.stmt_inner(s)?;
        // The stubs of its converting reads, after its code (`convert`).
        self.flush_stubs(stubs, s.span().lo)?;
        debug_assert_eq!(self.mark(), before, "tsun: internal error: a statement left registers allocated: {s:?}");
        Ok(())
    }

    /// The code from here on came from `lo`: a statement's start, and what a minifier makes of
    /// statements (an element of a comma expression, the branch of a `&&`, `||`, `??` or `?:`
    /// whose value is dropped or returned, an arrow's expression body), so that a stack names the
    /// statement a frame is in, not the first of those a minifier joined. A node the compiler or
    /// a bundler made up has no place (a dummy span): its code takes the position before it.
    pub(super) fn position(&mut self, lo: BytePos) {
        if lo.is_dummy() {
            return;
        }
        let pc = self.here() as u32;
        let positions = &mut self.f().positions;
        match positions.last_mut() {
            Some(last) if last.0 == pc => last.1 = lo,
            _ => positions.push((pc, lo)),
        }
    }

    /// The body of an `if` or of a loop: a statement, but not a declaration (strict JS allows a
    /// function or a `let` there only inside a block; a `var` is a statement).
    pub(super) fn sub_stmt(&mut self, s: &Stmt) -> R<()> {
        if let Stmt::Decl(d) = s
            && !erased(d)
            && !matches!(d, Decl::Var(v) if v.kind == VarDeclKind::Var)
        {
            return Err(self.err(s.span(), "a declaration cannot be the body of `if` or of a loop: put it in a block"));
        }
        self.stmt(s)
    }

    fn stmt_inner(&mut self, s: &Stmt) -> R<()> {
        match s {
            Stmt::Empty(_) => {}
            Stmt::Block(b) => self.scoped(&b.stmts)?,
            Stmt::Expr(e) => self.discard(&e.expr)?,
            Stmt::Decl(d) if erased(d) => {}
            // Hoisted by `body`.
            Stmt::Decl(Decl::Fn(_)) => {}
            Stmt::Decl(Decl::Var(v)) => self.var_init(v)?,
            Stmt::Decl(Decl::Class(c)) => self.class_decl(c)?,
            Stmt::Return(r) => {
                if self.f().is_main() {
                    return Err(self.err(r.span, "`return` outside a function"));
                }
                let m = self.mark();
                let ret = self.f().ret;
                let async_gen = self.f().generator && self.f().asynk;
                if let Some(e) = &r.arg
                    && ret == Ty::Dyn
                    && !async_gen
                    && self.f().tries.is_empty()
                {
                    return self.ret_expr(e, r.span);
                }
                // The finalizers it crosses run after the value is computed and may change a
                // variable it read: then the value goes to a temporary of its own.
                let copy = self.crosses_finally(0);
                // `return void 0` is `return;` (not in an async generator, which awaits a value).
                let undef = |c: &Self, e: &Expr| ret == Ty::Dyn && !async_gen && c.const_prim(e) == Some(Value::UNDEFINED);
                // The table's entry of the result, to blame for an error.
                let blame: Vec<_> = self.f().sig.as_ref().and_then(|s| s.ret_key).into_iter().collect();
                let reg = match &r.arg {
                    Some(e) if undef(self, e) => None,
                    Some(e) if copy => {
                        let t = self.alloc(1, r.span)?;
                        if ret != Ty::Dyn {
                            self.texpr_to(e, t, ret, "the result", &blame)?
                        } else if let Some((o, place)) = self.result_literal(e) {
                            self.object_lit_in(o, t, Some(place))?
                        } else {
                            self.expr_to(e, t)?
                        }
                        Some(t)
                    }
                    Some(e) if ret != Ty::Dyn => Some(self.texpr_any(e, ret, "the result", &blame)?),
                    Some(e) => Some(self.result_any(e)?),
                    None if ret != Ty::Dyn => {
                        let msg = format!("`return` without a value in a function that returns {}", ret.name());
                        self.type_note(r.span, &msg, blame)?;
                        None
                    }
                    None => None,
                };
                // An async generator awaits what it returns, inside the tries it returns from.
                let reg = match reg {
                    Some(reg) if async_gen => Some(self.await_reg(reg, r.span)?),
                    reg => reg,
                };
                let left = self.leave_tries(0)?;
                match reg {
                    Some(reg) => self.ret(reg),
                    None => self.ret_undef(r.span)?,
                }
                self.reenter_tries(left);
                self.release(m);
            }
            Stmt::If(i) => {
                let jf = self.cond(&i.test, false)?;
                self.sub_stmt(&i.cons)?;
                if let Some(alt) = &i.alt {
                    let j = self.jmp();
                    let here = self.here();
                    self.patch_all(jf, here)?;
                    self.sub_stmt(alt)?;
                    let here = self.here();
                    self.patch(j, here)?;
                } else {
                    let here = self.here();
                    self.patch_all(jf, here)?;
                }
            }
            Stmt::While(w) => self.loop_(&[], None, Some(&w.test), None, &w.body)?,
            Stmt::DoWhile(d) => self.do_while(d)?,
            Stmt::ForOf(f) => self.for_of(f)?,
            Stmt::ForIn(f) => self.for_in(f)?,
            Stmt::Switch(sw) => self.switch(sw)?,
            Stmt::Labeled(l) => self.labeled(l)?,
            Stmt::For(f) => {
                let m = self.mark();
                self.f().scopes.push(Vec::new());
                match &f.init {
                    Some(VarDeclOrExpr::VarDecl(v)) => {
                        self.declare_vars(v)?;
                        self.var_init(v)?;
                    }
                    Some(VarDeclOrExpr::Expr(e)) => self.discard(e)?,
                    None => {}
                }
                // The head's captured variables: each iteration gets its own copy.
                let head: Vec<(usize, Ty)> = self
                    .f()
                    .scopes
                    .last()
                    .unwrap()
                    .iter()
                    .filter_map(|l| match l.b {
                        Binding::Cell(r) => Some((r, l.ty)),
                        _ => None,
                    })
                    .collect();
                let decl = match &f.init {
                    Some(VarDeclOrExpr::VarDecl(v)) => Some(&**v),
                    _ => None,
                };
                self.loop_(&head, decl, f.test.as_deref(), f.update.as_deref(), &f.body)?;
                self.f().scopes.pop();
                self.release(m);
            }
            Stmt::Break(b) => self.break_stmt(b)?,
            Stmt::Continue(c) => self.continue_stmt(c)?,
            Stmt::Throw(t) => self.throw_stmt(t)?,
            Stmt::Try(t) => self.try_stmt(t)?,
            Stmt::Decl(Decl::TsModule(m)) => return Err(self.err(m.span, "a TypeScript `namespace` is not supported: use an object, or a bundler's module")),
            other => return Err(self.err(other.span(), "statement is not supported yet")),
        }
        Ok(())
    }

    /// The test sits at the bottom, so an iteration costs one conditional jump.
    /// `head`: the registers of a `for` head's captured variables. A closure made in one
    /// iteration keeps that iteration's value, so each is moved to a fresh cell before the update.
    fn loop_(&mut self, head: &[(usize, Ty)], decl: Option<&VarDecl>, test: Option<&Expr>, update: Option<&Expr>, body: &Stmt) -> R<()> {
        // A proof holds for this compilation of the loop only: a copy of a `finally` compiles
        // the same loop again, with the same spans, where it must be proven again.
        let proved = match test {
            Some(t) => self.prove_counter(t, update, body, decl),
            None => Default::default(),
        };
        let enter = test.map(|_| self.jmp());
        let top = self.here();
        self.push_loop_targets();
        self.sub_stmt(body)?;
        let cont = self.here();
        for &(r, ty) in head {
            self.copy_cell(r, ty, body.span())?;
        }
        if let Some(u) = update {
            self.discard(u)?;
        }
        let test_pos = self.here();
        if let Some(j) = enter {
            self.patch(j, test_pos)?;
        }
        match test {
            Some(t) => {
                let back = self.cond(t, true)?;
                self.patch_all(back, top)?;
            }
            None => {
                let j = self.jmp();
                self.patch(j, top)?;
            }
        }
        let continues = self.f().continues.pop().unwrap();
        self.patch_all(continues.jumps, cont)?;
        let breaks = self.f().breaks.pop().unwrap();
        let end = self.here();
        self.patch_all(breaks.jumps, end)?;
        self.unprove(proved);
        Ok(())
    }

    pub(super) fn var_init(&mut self, v: &VarDecl) -> R<()> {
        if v.kind == VarDeclKind::Var {
            return self.var_stmt(v);
        }
        for d in &v.decls {
            let Pat::Ident(id) = &d.name else {
                self.init_pattern(&d.name, d.init.as_deref(), d.span)?;
                continue;
            };
            let name = id.id.sym.as_str();
            let (ty, from) = self.binding_ty(id);
            let blame: Vec<_> = from.into_iter().collect();
            let place = format!("`{name}`");
            // Declared by `body` / the `for` head; the innermost binding is this one.
            // A variable declared `f64[]` / `i32[]` makes the array it starts with dense.
            let dense = self.dense_var(name);
            if dense.is_some()
                && let Some(e) = &d.init
            {
                self.check_dense_literal(e)?;
            }
            // A type the inference decided (`infer`): its flows are the inference's.
            let inferred = self.find(name).is_some_and(|(l, _)| l.inf.inferred);
            // A typed field a bundler wrote out (`declare_vars`): its type is the binding's.
            let stored = self.find(name).is_some_and(|(l, _)| l.inf.stored);
            let ty = if inferred || stored { self.var_ty(name) } else { ty };
            let decided = self.f().inferred.get(&(id as *const BindingIdent as usize)).copied().filter(|_| inferred);
            match self.resolve(name) {
                Some(Resolved::Reg(r)) if decided.is_some() => {
                    match &d.init {
                        Some(e) => self.infer_to(e, r, ty)?,
                        // `let x;`: undefined, converted (`infer`).
                        None => self.load_val(r, Value::number(f64::NAN))?,
                    }
                    // A variable written once has its initialiser's range (`typed::range_of`).
                    if decided.is_some_and(|d| d.once)
                        && let Some(init) = &d.init
                    {
                        let range = self.range_of(init);
                        self.set_range(name, range);
                    }
                }
                Some(Resolved::Reg(r)) => match &d.init {
                    Some(e) if ty != Ty::Dyn && stored => self.stored_to(e, r, ty)?,
                    None if stored => self.load_val(r, if ty == Ty::F64 { Value::number(f64::NAN) } else { Value::int(0) })?,
                    Some(e) if ty != Ty::Dyn => self.texpr_to(e, r, ty, &place, &blame)?,
                    // Integer arithmetic no range keeps in int32 (`infer::Decided::numeric`): the
                    // generic instructions, an int32 while it fits.
                    Some(e) if self.find(name).is_some_and(|(l, _)| l.inf.numeric) && self.plain_arith(e) => self.int_arith_to(e, r)?,
                    Some(e) => {
                        // A literal of the type the binding is declared with, in that type's layout.
                        match self.binding_literal(name, e, id.type_ann.as_deref()) {
                            Some((o, place)) => self.object_lit_in(o, r, Some(place))?,
                            None => self.expr_to_named(e, r, name)?,
                        }
                        self.dense_store(r, dense);
                    }
                    None => {
                        self.emit(enc_abc(Op::LoadPrim, r as u32, 0, 0));
                    }
                },
                Some(loc) => {
                    if let Some(e) = &d.init {
                        let m = self.mark();
                        let t = if ty != Ty::Dyn && stored {
                            let t = self.alloc(1, e.span())?;
                            self.stored_to(e, t, ty)?;
                            t
                        } else if ty != Ty::Dyn {
                            self.texpr_any(e, ty, &place, &blame)?
                        } else if let Some((o, at)) = self.binding_literal(name, e, id.type_ann.as_deref()) {
                            let t = self.alloc(1, o.span)?;
                            self.object_lit_in(o, t, Some(at))?;
                            t
                        } else {
                            self.expr_any_named(e, name)?
                        };
                        self.dense_store(t, dense);
                        self.store_var(loc, t)?;
                        self.release(m);
                    }
                }
                None => unreachable!(),
            }
            self.set_ready(name);
        }
        Ok(())
    }
}
