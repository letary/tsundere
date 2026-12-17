//! Functions as values and objects: `this`, function and arrow expressions (their `name`, a named
//! function expression's own name), `new`, `new.target`, object literals (methods, getters and
//! setters, computed keys, spread), `in` and `delete`.
//!
//! `this` is a binding named "this" in every function but an arrow, at register 0 (where the
//! call puts it): an arrow resolves the name like any other, so it reaches the enclosing
//! function's through a captured cell (`Captures` records "this" when an arrow reads it, and the
//! function boxes register 0 as it boxes a captured parameter).
//!
//! A function's `name` is its declared name, else the name of the binding or property it is
//! defined into (`expr_to_named`: `const f = () => {}`, `x = function () {}`, `{ f() {} }`); the
//! compiler gives anonymous ones a marker that reads as "" (`<fn>`, `<arrow>`, ...). A named
//! function expression sees its own name: a constant bound to the running function
//! (`LoadCallee`), unless a parameter or a declaration of its body shadows it.
//!
//! An object literal is one `NewObj` with its final shape while its properties are plain (a name
//! or a number as the key, given once); from the first one that is not (a computed key, a
//! getter or a setter, a spread, a repeated key, `__proto__: v`) on, each property is defined on
//! the object in order (`DefProp`, `CopyProps`), never through a setter. The object is made with
//! room for all of them inline. `__proto__: v` sets the prototype (`DEF_PROTO`); a second one
//! is an early error. When a method, getter or setter of the literal reads `super`, the literal
//! is its home object: kept in a hidden binding of its own (`%home<n>`, the literal's number in
//! the module), as a class keeps its prototype (`class.rs`).
//!
//! A literal that is the value of a place declared with an object type whose properties are
//! declared `f64` / `i32` (`structs::LiteralPlace`: a binding, a function's result, an instance
//! field, a parameter of the module's function it is passed to, a property of such a literal) is
//! made in the type's typed layout when it qualifies (`rules::literal_layout`): `NewObj` with a
//! shape whose number slots have kinds (docs/objects.md, "Literal layouts"), each typed property's
//! value converted to its kind right after it is made, as every store into the slot converts
//! (`typed::slot_value_to`).

use tsundere_core::build::{atom_text, intern, number_key, typed_literal_shape};
use tsundere_core::interp::{DEF_GETTER, DEF_NAME, DEF_PROTO, DEF_SETTER, SUPER_KEY_REG};
use tsundere_core::opcode::{Op, enc_abc};
use swc_common::{Span, Spanned};
use swc_ecma_ast::*;
use swc_ecma_visit::{Visit, VisitWith};

use super::class::FnClass;
use super::expr::unparen;
use super::scope::{Binding, Captures, Kind, Local, Resolved};
use super::strings::{literal_key, str_atom};
use super::structs::{LiteralPlace, Placed};
use super::typed::Ty;
use super::{Body, Compiler, FnKind, R};

/// What the next function compiled gets before its parameters (`Compiler::pending`, taken by
/// `declare_this`): its own name, the home object of `super`.
pub(super) struct Pending {
    pub(super) class: FnClass,
}

/// A literal property key: its atom and its text (the `name` of a function defined under it).
pub(super) fn static_key(k: &PropName) -> Option<(u32, String)> {
    let atom = match k {
        PropName::Ident(id) => intern(id.sym.as_str()),
        PropName::Str(st) => str_atom(st),
        // `{ 1: x }` is the property "1", as `o[1]` reads it; `{ 1n: x }` too.
        PropName::Num(n) => number_key(n.value),
        PropName::BigInt(b) => intern(&b.value.to_string()),
        _ => return None,
    };
    Some((atom, atom_text(atom)))
}

/// IsAnonymousFunctionDefinition: a function, arrow or class expression without a name of its
/// own, which takes the name of what it is defined into.
pub(super) fn anonymous_fn(e: &Expr) -> bool {
    match unparen(e) {
        Expr::Fn(f) => f.ident.is_none(),
        Expr::Class(c) => c.ident.is_none(),
        Expr::Arrow(_) => true,
        _ => false,
    }
}

/// Whether a function's body or parameters declare `name` at their top level, which shadows a
/// named function expression's own name everywhere in it.
fn shadows(params: &[Pat], stmts: &[Stmt], name: &str) -> bool {
    params.iter().any(|p| matches!(p, Pat::Ident(id) if id.id.sym.as_str() == name))
        || stmts.iter().any(|s| match s {
            Stmt::Decl(Decl::Fn(f)) => f.ident.sym.as_str() == name,
            Stmt::Decl(Decl::Class(c)) => c.ident.sym.as_str() == name,
            Stmt::Decl(Decl::Var(v)) => v.decls.iter().any(|d| matches!(&d.name, Pat::Ident(id) if id.id.sym.as_str() == name)),
            _ => false,
        })
}

/// Finds `new.target` in a function's own code (not in a nested function or class).
struct NewTargetUse(bool);

impl Visit for NewTargetUse {
    fn visit_meta_prop_expr(&mut self, n: &MetaPropExpr) {
        self.0 |= n.kind == MetaPropKind::NewTarget;
    }
    fn visit_function(&mut self, _: &Function) {}
    fn visit_class(&mut self, _: &Class) {}
}

impl Compiler {
    // -----------------------------------------------------------------------------------------
    // `this`, the function's own name, `new.target`

    /// Declares `this` at register 0 of the function just pushed (not an arrow), a cell when an
    /// arrow inside reads it (`box_params` boxes it; the module's top level boxes it here), and
    /// takes what `pending` says about the function and whether its `body` reads `new.target`.
    pub(super) fn declare_this(&mut self, body: &Body, span: Span) -> R<()> {
        let pending = self.pending.take();
        if self.f().kind == FnKind::Arrow {
            return Ok(());
        }
        // A constructor that defines its class's fields in its own code (`class::inline_fields`):
        // an arrow function in an initialiser may read `this`.
        if let Some(init) = pending.as_ref().and_then(|p| p.class.inline_init.clone()) {
            for e in init.values() {
                let names = Captures::of(&[], &Body::Expr(e));
                self.f().captured.extend(names);
            }
        }
        let reads_new_target = match body {
            Body::Block(stmts) => {
                let mut v = NewTargetUse(false);
                stmts.visit_with(&mut v);
                v.0
            }
            Body::Expr(_) => false,
        };
        let b = if self.f().captured.contains("this") { Binding::Cell(0) } else { Binding::Reg(0) };
        self.f().scopes[0].push(Local { name: "this".into(), b, ty: Ty::Dyn, ready: true, kind: Kind::Param, from: None, pred: Default::default(), inf: Default::default(), class_of: None });
        if self.f().is_main() && b == Binding::Cell(0) {
            self.fresh_cell(0, Ty::Dyn, span)?;
        }
        let mut class = pending.map(|p| p.class).unwrap_or_default();
        class.reads_new_target = reads_new_target;
        self.f().class = Some(class);
        Ok(())
    }

    /// What a function does before its body, once its parameters have registers and before their
    /// defaults run (`params` calls it): a class constructor's prologue (`class`), a function that
    /// reads `new.target` takes it, a named function expression binds its own name. Its first
    /// instruction takes the new target `New` left in the VM, before a default could call out.
    pub(super) fn fn_prologue(&mut self, span: Span) -> R<()> {
        if self.f().kind == FnKind::Ctor {
            return self.ctor_prologue(span);
        }
        let uses = self.f().class.as_ref().is_some_and(|c| c.reads_new_target);
        if uses && self.f().kind == FnKind::Function {
            self.f().flags |= tsundere_core::func::NEW_TARGET;
            self.take_new_target(false, span)?;
        }
        let self_name = self.f().class.as_ref().and_then(|c| c.self_name.clone());
        if let Some(name) = self_name {
            match self.declare(&name, Ty::Dyn, Kind::Const, false, span)? {
                Binding::Reg(r) => {
                    self.emit(enc_abc(Op::LoadCallee, r as u32, 0, 0));
                }
                Binding::Cell(r) => {
                    let t = self.alloc(1, span)?;
                    self.emit(enc_abc(Op::LoadCallee, t as u32, 0, 0));
                    self.store_var(Resolved::Cell(r), t)?;
                    self.release(t);
                }
                Binding::Slot(_) => unreachable!("a function's own name at module level"),
            }
            self.set_ready(&name);
        }
        Ok(())
    }

    /// The new target `New` handed to this frame, into a hidden local `%nt` (`NewTarget`), a cell
    /// when an arrow function inside reads it (`Captures`); `class`: a call without `new` is a
    /// TypeError.
    pub(super) fn take_new_target(&mut self, class: bool, span: Span) -> R<()> {
        match self.declare("%nt", Ty::Dyn, Kind::Const, false, span)? {
            Binding::Reg(r) => {
                self.emit(enc_abc(Op::NewTarget, r as u32, 0, class as u32));
            }
            Binding::Cell(r) => {
                let t = self.alloc(1, span)?;
                self.emit(enc_abc(Op::NewTarget, t as u32, 0, class as u32));
                self.store_var(Resolved::Cell(r), t)?;
                self.release(t);
            }
            Binding::Slot(_) => unreachable!("a function's new target at module level"),
        }
        self.set_ready("%nt");
        Ok(())
    }

    /// `dst = this`: register 0, or the enclosing function's (an arrow's), checked where a
    /// derived constructor may not have bound it yet.
    pub(super) fn this_to(&mut self, dst: usize, span: Span) -> R<()> {
        let Some(loc) = self.resolve("this") else { return Err(self.err(span, "`this` is not supported here")) };
        self.load_var(dst, loc)?;
        if self.this_may_be_unbound() {
            self.emit(enc_abc(Op::CheckThis, dst as u32, 0, 0));
        }
        Ok(())
    }

    /// The function whose `this` the code being compiled sees: the innermost that is not an arrow.
    pub(super) fn this_fn(&self) -> &super::FnCtx {
        self.fns.iter().rev().find(|f| f.kind != FnKind::Arrow).unwrap()
    }

    /// `new.target`: the hidden local of a function that reads it (`fn_prologue`), an arrow
    /// function's being the enclosing function's; undefined in a method, which is never
    /// constructed (GetNewTarget, ECMA-262 9.4.5).
    pub(super) fn meta_prop(&mut self, mp: &MetaPropExpr, dst: usize) -> R<()> {
        if mp.kind != MetaPropKind::NewTarget {
            return Err(self.err(mp.span, "`import.meta` is not supported"));
        }
        match self.this_fn().kind {
            FnKind::Main => return Err(self.err(mp.span, "new.target expression is not allowed here")),
            FnKind::Method => {
                self.emit(enc_abc(Op::LoadPrim, dst as u32, 0, 0));
                return Ok(());
            }
            _ => {}
        }
        match self.resolve("%nt") {
            Some(loc) => self.load_var(dst, loc),
            None => Err(self.err(mp.span, "`new.target` is not supported here")),
        }
    }

    // -----------------------------------------------------------------------------------------
    // Function and arrow expressions, named

    /// `e` into `dst`, where it is defined under `name` (a binding, a property): an anonymous
    /// function, arrow or class gets that name.
    pub(super) fn expr_to_named(&mut self, e: &Expr, dst: usize, name: &str) -> R<()> {
        match unparen(e) {
            Expr::Fn(f) if f.ident.is_none() => self.fn_expr(f, dst, Some(name)),
            Expr::Arrow(a) => self.arrow_expr(a, dst, Some(name)),
            Expr::Class(c) if c.ident.is_none() => self.class_expr(c, dst, Some(name)),
            _ => self.expr_to(e, dst),
        }
    }

    /// `expr_any` with `expr_to_named`'s naming.
    pub(super) fn expr_any_named(&mut self, e: &Expr, name: &str) -> R<usize> {
        if matches!(unparen(e), Expr::Fn(_) | Expr::Arrow(_) | Expr::Class(_)) {
            let t = self.alloc(1, e.span())?;
            self.expr_to_named(e, t, name)?;
            return Ok(t);
        }
        self.expr_any(e)
    }

    pub(super) fn arrow_expr(&mut self, a: &ArrowExpr, dst: usize, name: Option<&str>) -> R<()> {
        self.note_result(a.span.lo);
        self.next_async = a.is_async;
        let body = match &*a.body {
            ArrowFunctionBody::FunctionBody(b) => Body::Block(&b.stmts),
            ArrowFunctionBody::Expr(e) => Body::Expr(e),
        };
        let sig = self.sig_of(&a.params, a.return_type.as_deref(), a.span.lo);
        // Called as a value: its typed parameters are gates at its entry (`gated`).
        let sig = self.gated(sig, a.is_async || a.is_generator, a.span)?;
        let proto = self.function(name.unwrap_or("<arrow>"), FnKind::Arrow, &a.params, body, a.span, sig.as_ref())?;
        self.closure(dst, proto)
    }

    pub(super) fn fn_expr(&mut self, f: &FnExpr, dst: usize, name: Option<&str>) -> R<()> {
        let func = &f.function;
        self.note_result(func.span.lo);

        let params: Vec<Pat> = func.params.iter().map(|p| p.pat.clone()).collect();
        let Some(body) = &func.body else { return Err(self.err(func.span, "function without a body")) };
        let sig = self.sig_of(&params, func.return_type.as_deref(), func.span.lo);
        let sig = self.gated(sig, func.is_async || func.is_generator, func.span)?;
        let (name, self_name) = match &f.ident {
            Some(id) => {
                let n = id.sym.to_string();
                let bound = (!shadows(&params, &body.stmts, &n)).then(|| n.clone());
                (n, bound)
            }
            None => (name.unwrap_or("<fn>").to_string(), None),
        };
        self.pending = Some(Pending { class: FnClass { self_name, ..FnClass::default() } });
        self.next_generator = func.is_generator;
        self.next_async = func.is_async;
        let proto = self.function(&name, FnKind::Function, &params, Body::Block(&body.stmts), func.span, sig.as_ref())?;
        self.closure(dst, proto)
    }

    /// The declared types of a function that is called as a value (a method, an arrow, a function
    /// expression): no call can be checked, so each typed parameter is a gate at its entry (`+x` /
    /// `x | 0`, `params`), and its result is held to its type as any typed function's. The proto
    /// carries no signature: nothing trusts its parameters. A generator or an async function
    /// cannot declare them (their bodies run after the call returns). `None`: no types.
    pub(super) fn gated(&mut self, sig: super::typed::Sig, suspends: bool, span: Span) -> R<Option<super::typed::Sig>> {
        if !sig.typed() {
            return Ok(None);
        }
        if suspends {
            // Compiled untyped when the compile goes on (`table`).
            self.type_note(span, "a generator or async function cannot have typed parameters or a typed result", sig.keys())?;
            return Ok(None);
        }
        self.next_gated = true;
        Ok(Some(sig))
    }

    /// A method, getter or setter (of a class or an object literal): a function that is not a
    /// constructor, compiled with `class` (its home object for `super`). `None` for a member with
    /// no body (an overload signature, `abstract`), which defines nothing.
    pub(super) fn method(&mut self, f: &Function, name: &str, class: FnClass) -> R<Option<usize>> {

        let Some(body) = &f.body else { return Ok(None) };
        if let Some(p) = f.params.iter().find(|p| !p.decorators.is_empty()) {
            return Err(self.err(p.span, "decorators are not supported yet"));
        }
        let params: Vec<Pat> = f.params.iter().map(|p| p.pat.clone()).collect();
        let sig = self.sig_of(&params, f.return_type.as_deref(), f.span.lo);
        let sig = self.gated(sig, f.is_generator || f.is_async, f.span)?;
        self.note_result(f.span.lo);
        self.pending = Some(Pending { class });
        self.next_generator = f.is_generator;
        self.next_async = f.is_async;
        Ok(Some(self.function(name, FnKind::Method, &params, Body::Block(&body.stmts), f.span, sig.as_ref())?))
    }

    // -----------------------------------------------------------------------------------------
    // `new`

    /// `New w n save` and `NewEnd w save` (the window at `w` with the new target at `w + 3`): the
    /// result is left in `save`, a register below the window.
    pub(super) fn construct(&mut self, w: usize, n: usize, save: usize) {
        self.emit(enc_abc(Op::New, w as u32, n as u32, save as u32));
        self.emit(enc_abc(Op::NewEnd, w as u32, 0, save as u32));
    }

    /// `construct` of `new F(...)`, whose new target is the callee: `NewSelf` copies it to `w + 3`.
    pub(super) fn construct_self(&mut self, w: usize, n: usize, save: usize) {
        self.emit(enc_abc(Op::NewSelf, w as u32, n as u32, save as u32));
        self.emit(enc_abc(Op::NewEnd, w as u32, 0, save as u32));
    }

    // -----------------------------------------------------------------------------------------
    // Object literals

    pub(super) fn object_lit(&mut self, o: &ObjectLit, dst: usize) -> R<()> {
        self.object_lit_in(o, dst, None)
    }

    /// A literal of a typed place (`structs::literal_place`) into `dst`: an object literal in its
    /// type's layout, an array literal whose object literals are in its elements' type's.
    pub(super) fn placed_lit_in(&mut self, lit: Placed, dst: usize, place: LiteralPlace) -> R<()> {
        match lit {
            Placed::Object(o) => self.object_lit_in(o, dst, Some(place)),
            Placed::Array(a) => self.array_lit_in(a, dst, Some(&place)),
        }
    }

    /// `object_lit` of the value of a typed place (`place`, see the module comment): made in the
    /// layout of the place's type when it qualifies (`literal_layout`), and a property that is a
    /// literal of a typed place of its own made in that one's.
    pub(super) fn object_lit_in(&mut self, o: &ObjectLit, dst: usize, place: Option<LiteralPlace>) -> R<()> {
        if let Some(span) = duplicate_proto(o) {
            return Err(self.err(span, "Duplicate __proto__ fields are not allowed in object literals"));
        }
        // A method whose `super` is the literal's: the object in a hidden binding of its own
        // (`%home<n>`, named after the literal's number, so that an arrow inside a nested
        // literal still finds the enclosing one's: a tree a bundler made may give two literals
        // one place), stored once it is made.
        let m0 = self.mark();
        let home = o.props.iter().any(uses_super).then(|| {
            self.literals += 1;
            format!("%home{}", self.literals)
        });
        if let Some(h) = &home {
            self.f().scopes.push(Vec::new());
            self.f().captured.insert(h.clone());
            self.declare(h, Ty::Dyn, Kind::Let, false, o.span)?;
            self.set_ready(h);
        }
        // The plain prefix: `NewObj` with its shape.
        let mut keys = Vec::new();
        let mut names = Vec::new();
        for p in &o.props {
            let PropOrSpread::Prop(p) = p else { break };
            let key = match &**p {
                Prop::KeyValue(kv) if !is_proto(&kv.key) => static_key(&kv.key),
                Prop::Shorthand(id) => Some((intern(id.sym.as_str()), id.sym.to_string())),
                Prop::Method(m) => static_key(&m.key),
                _ => None,
            };
            match key {
                Some((atom, text)) if !keys.contains(&atom) && keys.len() < 60 => {
                    keys.push(atom);
                    names.push(text);
                }
                _ => break,
            }
        }
        let prefix = keys.len();
        // The kind of each key's slot in the layout of the place's type, when it is made in one.
        let kinds = match &place {
            Some(p) => self.literal_layout(o, &names, p)?,
            None => None,
        };
        let cap = o.props.len().clamp(prefix.max(1), 60.max(prefix));
        let m = self.mark();
        let first = self.alloc(prefix.max(1), o.span)?;
        for (i, p) in o.props.iter().take(prefix).enumerate() {
            let PropOrSpread::Prop(p) = p else { unreachable!() };
            match kinds.as_ref().map_or(Ty::Dyn, |k| k[i]) {
                Ty::Dyn => self.prop_value(p, first + i, &home, place.as_ref())?,
                // A typed property: a value or a shorthand (`literal_layout`), converted to its kind.
                k => match &**p {
                    Prop::KeyValue(kv) => self.slot_value_to(&kv.value, first + i, k, &names[i])?,
                    Prop::Shorthand(id) => self.slot_value_to(&Expr::Ident(id.clone()), first + i, k, &names[i])?,
                    _ => unreachable!("a typed property is a value"),
                },
            }
        }
        // The shape's capacity is the object's size: `NewObj` moves the prefix's values and
        // leaves the other slots undefined.
        let fields: Vec<(u32, tsundere_core::Ty)> = keys.iter().enumerate().map(|(i, a)| (*a, kinds.as_ref().map_or(Ty::Dyn, |k| k[i]).to_vm())).collect();
        let shape = typed_literal_shape(&fields, cap as u32) as u64;
        // The object goes into `first` itself when properties follow (`NewObj` moves the values
        // out first) or the methods need it; `dst` is written last either way.
        let obj = if prefix == o.props.len() && home.is_none() { dst } else { first };
        self.emit(enc_abc(Op::NewObj, obj as u32, first as u32, prefix as u32));
        self.emit(shape as u32);
        self.emit((shape >> 32) as u32);
        if let Some(h) = &home {
            let loc = self.resolve(h).unwrap();
            self.store_var(loc, obj)?;
        }
        for p in &o.props[prefix..] {
            self.define_prop(obj, p, &home, place.as_ref())?;
        }
        self.mov(dst, obj);
        self.release(m);
        if home.is_some() {
            self.f().scopes.pop();
        }
        self.release(m0);
        Ok(())
    }

    /// A method of a literal: its home object for `super` is the literal's (`home`).
    fn literal_method(&mut self, f: &Function, name: &str, home: &Option<String>) -> R<Option<usize>> {
        self.method(f, name, FnClass { home: home.clone(), ..FnClass::default() })
    }

    /// The value of a plain property into `dst`; `place`: the typed place of the literal, whose type
    /// may give the property a typed place of its own (a literal there is made in its layout).
    fn prop_value(&mut self, p: &Prop, dst: usize, home: &Option<String>, place: Option<&LiteralPlace>) -> R<()> {
        match p {
            Prop::KeyValue(kv) => {
                let name = static_key(&kv.key).map(|(_, t)| t).unwrap_or_default();
                if let Some((o, inner)) = place.and_then(|p| self.member_literal(p, &name, &kv.value)) {
                    return self.placed_lit_in(o, dst, inner);
                }
                self.expr_to_named(&kv.value, dst, &name)
            }
            Prop::Shorthand(id) => self.expr_to(&Expr::Ident(id.clone()), dst),
            Prop::Method(m) => {
                let name = static_key(&m.key).map(|(_, t)| t).unwrap_or_else(|| "<method>".into());
                let proto = self.literal_method(&m.function, &name, home)?;
                self.closure(dst, proto.unwrap())
            }
            _ => unreachable!("not a plain property"),
        }
    }

    /// One property after the plain prefix, defined on R[obj] (`DefProp`, `CopyProps`); `place` as
    /// `prop_value`'s.
    fn define_prop(&mut self, obj: usize, p: &PropOrSpread, home: &Option<String>, place: Option<&LiteralPlace>) -> R<()> {
        let m = self.mark();
        match p {
            PropOrSpread::Spread(s) => {
                let src = self.expr_any(&s.expr)?;
                self.emit(enc_abc(Op::CopyProps, obj as u32, src as u32, 0));
            }
            PropOrSpread::Prop(p) => {
                let (key, mode, span) = match &**p {
                    // The prototype, not a property; the value is not named after the key.
                    Prop::KeyValue(kv) if is_proto(&kv.key) => {
                        let v = self.expr_any(&kv.value)?;
                        self.def_prop(obj, v, DEF_PROTO, intern("__proto__"));
                        self.release(m);
                        return Ok(());
                    }
                    Prop::KeyValue(kv) => (&kv.key, 0, kv.key.span()),
                    Prop::Shorthand(id) => {
                        let v = self.alloc(1, id.span)?;
                        self.expr_to(&Expr::Ident(id.clone()), v)?;
                        self.def_prop(obj, v, 0, intern(id.sym.as_str()));
                        self.release(m);
                        return Ok(());
                    }
                    Prop::Method(mp) => (&mp.key, 0, mp.function.span),
                    Prop::Getter(g) => (&g.key, DEF_GETTER, g.span),
                    Prop::Setter(st) => (&st.key, DEF_SETTER, st.span),
                    Prop::Assign(a) => return Err(self.err(a.span, "`=` in an object literal is only valid in a pattern")),
                };
                let (aux, text) = self.prop_key(key)?;
                let v = self.alloc(1, span)?;
                let name = text.clone().unwrap_or_else(|| "<method>".into());
                // A computed key names what it defines: a method, an accessor, an anonymous
                // function as the value (NamedEvaluation), nothing else.
                let mut named = text.is_none();
                match &**p {
                    Prop::KeyValue(kv) => {
                        match text.as_ref().and_then(|t| place.and_then(|p| self.member_literal(p, t, &kv.value))) {
                            Some((o, inner)) => self.placed_lit_in(o, v, inner)?,
                            None => self.expr_to_named(&kv.value, v, &name)?,
                        }
                        named &= anonymous_fn(&kv.value);
                    }
                    Prop::Method(mp) => {
                        let proto = self.literal_method(&mp.function, &name, home)?;
                        self.closure(v, proto.unwrap())?;
                    }
                    Prop::Getter(g) => {
                        let proto = self.literal_method(&g.function, &format!("get {name}"), home)?;
                        self.closure(v, proto.ok_or_else(|| self.err(g.span, "an accessor without a body"))?)?;
                    }
                    Prop::Setter(st) => {
                        let proto = self.literal_method(&st.function, &format!("set {name}"), home)?;
                        self.closure(v, proto.ok_or_else(|| self.err(st.span, "an accessor without a body"))?)?;
                    }
                    _ => unreachable!(),
                }
                self.def_prop(obj, v, mode | if named { DEF_NAME } else { 0 }, aux);
            }
        }
        self.release(m);
        Ok(())
    }

    /// A property key as `DefProp`'s key word: an atom, or the register of a computed key converted
    /// at once (`ToKey`), before the value is evaluated. The text of a literal key.
    pub(super) fn prop_key(&mut self, key: &PropName) -> R<(u32, Option<String>)> {
        if let Some((atom, text)) = static_key(key) {
            return Ok((atom, Some(text)));
        }
        let PropName::Computed(c) = key else { return Err(self.err(key.span(), "property key is not supported yet")) };
        let k = self.alloc(1, c.span)?;
        self.expr_to(&c.expr, k)?;
        self.emit(enc_abc(Op::ToKey, k as u32, k as u32, 0));
        Ok((SUPER_KEY_REG | k as u32, None))
    }

    /// `DefProp obj v mode` + key.
    pub(super) fn def_prop(&mut self, obj: usize, v: usize, mode: u32, key: u32) {
        self.emit(enc_abc(Op::DefProp, obj as u32, v as u32, mode));
        self.emit(key);
    }

    // -----------------------------------------------------------------------------------------
    // `in`, `delete`

    /// `dst = left in right`; `#x in right` is a private name's test (`private`).
    pub(super) fn in_op(&mut self, b: &BinExpr, dst: usize) -> R<()> {
        if let Expr::PrivateName(p) = &*b.left {
            return self.private_in(p, &b.right, dst);
        }
        let m = self.mark();
        let l = self.operand(&b.left, &b.right)?;
        let r = self.expr_any(&b.right)?;
        self.emit(enc_abc(Op::In, dst as u32, l as u32, r as u32));
        self.release(m);
        Ok(())
    }

    /// `dst = delete arg`: a member is deleted (`DelProp`, `DelElem`); anything else is evaluated
    /// and gives true.
    pub(super) fn delete(&mut self, u: &UnaryExpr, dst: usize) -> R<()> {
        self.check_delete(&u.arg)?;
        let m = self.mark();
        match unparen(&u.arg) {
            Expr::Member(mem) => {
                let key: Vec<&Expr> = match &mem.prop {
                    MemberProp::Computed(c) => vec![&*c.expr],
                    _ => Vec::new(),
                };
                let obj = self.stable(&mem.obj, &key)?;
                // A name (or a string literal that is not an index) is an atom; anything else a
                // key in a register.
                let key: Result<u32, usize> = match &mem.prop {
                    MemberProp::Ident(id) => Ok(intern(id.sym.as_str())),
                    MemberProp::Computed(c) => match unparen(&c.expr) {
                        Expr::Lit(Lit::Str(st)) if literal_key(st).is_ok() => literal_key(st).map_err(|_| 0),
                        e => Err(self.expr_any(e)?),
                    },
                    MemberProp::PrivateName(n) => return Err(self.delete_private(n.span)),
                };
                match key {
                    Ok(atom) => {
                        self.emit(enc_abc(Op::DelProp, dst as u32, obj as u32, 0));
                        self.emit(atom);
                    }
                    Err(k) => {
                        self.emit(enc_abc(Op::DelElem, dst as u32, obj as u32, k as u32));
                    }
                }
            }
            Expr::Ident(id) => return Err(self.err(id.span, "`delete` of a variable is not allowed in strict mode")),
            Expr::OptChain(OptChainExpr { base, .. })
                if matches!(&**base, OptChainBase::Member(MemberExpr { prop: MemberProp::PrivateName(_), .. })) =>
            {
                return Err(self.delete_private(u.span));
            }
            Expr::SuperProp(sp) => return self.super_delete(sp, dst),
            e => {
                self.discard(e)?;
                self.emit(enc_abc(Op::LoadPrim, dst as u32, 3, 0));
            }
        }
        self.release(m);
        Ok(())
    }
}

/// The second `__proto__: v` of a literal, an early error (ECMA-262 13.2.5.1).
fn duplicate_proto(o: &ObjectLit) -> Option<Span> {
    let mut seen = false;
    for p in &o.props {
        if let PropOrSpread::Prop(p) = p
            && let Prop::KeyValue(kv) = &**p
            && is_proto(&kv.key)
        {
            if seen {
                return Some(kv.key.span());
            }
            seen = true;
        }
    }
    None
}

/// Whether a method, getter or setter of a literal reads `super` (in its own code, arrows
/// included): its home object is the literal.
fn uses_super(p: &PropOrSpread) -> bool {
    let PropOrSpread::Prop(p) = p else { return false };
    let f = match &**p {
        Prop::Method(m) => &m.function,
        Prop::Getter(g) => &g.function,
        Prop::Setter(st) => &st.function,
        _ => return false,
    };
    let mut v = SuperUse(false);
    f.params.visit_with(&mut v);
    f.body.visit_with(&mut v);
    v.0
}

/// Finds `super` in a function's own code: a nested function has a home of its own, or none.
/// A nested class's members are functions too; what is left of a class (its constructor, its
/// computed keys) may count where it need not, which only costs the binding.
struct SuperUse(bool);

impl Visit for SuperUse {
    fn visit_super(&mut self, _: &Super) {
        self.0 = true;
    }
    fn visit_function(&mut self, _: &Function) {}
}

/// `__proto__: v` (a name or a string, not computed, not shorthand) sets the prototype instead of
/// making a property.
fn is_proto(k: &PropName) -> bool {
    match k {
        PropName::Ident(id) => id.sym == "__proto__",
        PropName::Str(st) => st.value == "__proto__",
        _ => false,
    }
}
