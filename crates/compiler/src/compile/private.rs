//! Private names (`#x`): what a class body declares, how a reference finds its declaration, and
//! the code of a read, a write and `#x in o` (the VM's side is `tsundere_core::interp`'s `private.rs`).
//!
//! A class body's private names are a lexical scope of their own (`Compiler::privates`, the
//! innermost class last): `#x` means the `#x` of the innermost enclosing class that declares it,
//! from anywhere in that class (its methods, field initialisers, static blocks, computed keys,
//! and the functions and classes nested in them). The heritage (`extends ...`) is outside its
//! class's scope. A name no enclosing class declares is an early error, as are the others below:
//! a pass over the whole module finds them before anything is compiled (`Early`), so that they
//! come before any other refusal of the compiler's, and the compiler meets each again where it
//! compiles it.
//!
//! Each evaluation of a class makes its names anew (`NewPriv`, `declare_privates`) into hidden
//! bindings of the class scope, named after the class (`PrivRef`) so that an inner class's never
//! shadows them by accident: a field's key, a method's function, an accessor's getter and setter,
//! and the class's brands, one for its instances (it has private methods or accessors) and one
//! for itself (it has static ones). The functions of the class reach them as captured variables,
//! as they reach `%home`, or, for a class that runs once (module code outside any loop), as
//! module slots. The fields are defined where the public ones are (`class.rs`), the instance
//! brand first (`%init`), the static brand before the static fields and blocks.
//!
//! - `o.#f`, `o.#f = v` (a field): `GetPriv` / `SetPriv` with the key in a register.
//! - `o.#m` (a method): `CheckPriv` of the brand, then the function; a write is a TypeError
//!   after the check, as JS orders them.
//! - `o.#a`, `o.#a = v` (an accessor): the check, then a call of the getter / setter with `o` as
//!   `this`; a missing half is a TypeError after the check.
//! - `#x in o`: `HasPriv` with the key or the brand.
//!
//! The early errors besides an undeclared name: a name declared twice in one class (but a getter
//! and a setter, both static or neither), `#constructor`, a name that is no identifier (an
//! escape the parser let through), the `#` itself written as an escape, `delete` of a private
//! member, and a private name anywhere but before `in` and after `.`.

use tsundere_core::build::intern;
use tsundere_core::interp::{PRIV_BRAND, PRIV_STATIC, PRIV_WRITE};
use tsundere_core::opcode::{Op, enc_abc};
use swc_common::Span;
use swc_ecma_ast::*;
use swc_ecma_visit::{Visit, VisitWith};

use super::expr::unparen;
use super::scope::{Binding, Kind, Local};
use super::typed::Ty;
use super::{Compiler, R};

/// What a private name is in its class.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum PrivKind {
    Field,
    Method,
    /// A getter, a setter, or both.
    Accessor { get: bool, set: bool },
}

/// A private name as its class declares it.
#[derive(Clone)]
pub(super) struct PrivDecl {
    /// Without the `#`.
    pub(super) name: String,
    pub(super) kind: PrivKind,
    pub(super) is_static: bool,
}

/// The private names of one class body, while it is compiled.
pub(super) struct PrivScope {
    /// The class's number in the module (`Compiler::classes`): what its bindings are named after.
    id: usize,
    names: Vec<PrivDecl>,
}

/// A reference to a private name, resolved to its declaration.
#[derive(Clone)]
pub(super) struct PrivRef {
    name: String,
    class: usize,
    kind: PrivKind,
    is_static: bool,
    span: Span,
}

impl PrivRef {
    /// `#x`.
    fn text(&self) -> String {
        format!("#{}", self.name)
    }

    /// The binding that holds a field's key or a method's function.
    fn binding(&self) -> String {
        binding("", &self.name, self.class)
    }

    /// The binding of the brand the access checks.
    fn brand(&self) -> String {
        brand(self.class, self.is_static)
    }
}

/// The binding of a private name of class `class`: `#x@3` (a field's key, a method's function),
/// `get #x@3`, `set #x@3` (an accessor's halves; `half` is "get " or "set ").
fn binding(half: &str, name: &str, class: usize) -> String {
    format!("{half}#{name}@{class}")
}

/// The binding of a class's brand: its instances' or (`is_static`) its own.
pub(super) fn brand(class: usize, is_static: bool) -> String {
    format!("%{}brand@{class}", if is_static { "s" } else { "" })
}

/// Whether the class has private methods or accessors of that placement: a brand for them.
pub(super) fn has_brand(decls: &[PrivDecl], is_static: bool) -> bool {
    decls.iter().any(|d| d.kind != PrivKind::Field && d.is_static == is_static)
}

/// The message of a private name where only `#x in o` or `o.#x` may have one.
const BARE: &str = "a private name can only be read as `o.#x` or tested with `#x in o`";

/// The private names a class body declares, in order, a getter and its setter as one; or the
/// first early error of the declarations.
fn decls(c: &Class) -> Result<Vec<PrivDecl>, (Span, String)> {
    let mut decls: Vec<PrivDecl> = Vec::new();
    for member in &c.body {
        let (key, kind, is_static) = match member {
            ClassMember::PrivateProp(p) => (&p.key, PrivKind::Field, p.is_static),
            ClassMember::PrivateMethod(m) => {
                if m.function.body.is_none() {
                    return Err((m.span, "a private method needs a body".into()));
                }
                let kind = match m.kind {
                    MethodKind::Method => PrivKind::Method,
                    MethodKind::Getter => PrivKind::Accessor { get: true, set: false },
                    MethodKind::Setter => PrivKind::Accessor { get: false, set: true },
                };
                (&m.key, kind, m.is_static)
            }
            _ => continue,
        };
        if key.name == "constructor" {
            return Err((key.span, "`#constructor` is not a valid private name".into()));
        }
        match decls.iter_mut().find(|d| d.name == key.name.as_str()) {
            None => decls.push(PrivDecl { name: key.name.to_string(), kind, is_static }),
            // A getter and a setter make one accessor, when both are static or neither is.
            Some(d) => match (d.kind, kind) {
                (PrivKind::Accessor { get: g1, set: s1 }, PrivKind::Accessor { get: g2, set: s2 })
                    if d.is_static == is_static && !(g1 && g2) && !(s1 && s2) =>
                {
                    d.kind = PrivKind::Accessor { get: g1 || g2, set: s1 || s2 };
                }
                _ => return Err((key.span, format!("`#{}` is declared twice in one class", key.name))),
            },
        }
    }
    Ok(decls)
}

/// The early errors of private names in a whole module, found before anything is compiled, so
/// that a module with one fails as a SyntaxError would, whatever else in it the compiler would
/// reject first (a form it does not support): the declarations' (`decls`), a name that is no
/// identifier, a `#` written as an escape, a reference no enclosing class declares (the heritage
/// is outside its class), `delete` of a private member and a private name alone. The compiler
/// meets each again where it compiles it (but the escaped `#`, which it takes for a name). (The
/// parser rejects white space or a comment between `#` and the name.)
#[derive(Default)]
pub(super) struct Early {
    /// The names of the class bodies around the node visited, the innermost last.
    scopes: Vec<Vec<PrivDecl>>,
    first: Option<(Span, String)>,
}

impl Early {
    pub(super) fn of(m: &Module) -> Option<(Span, String)> {
        let mut e = Early::default();
        m.visit_with(&mut e);
        e.first
    }

    fn found(&mut self, span: Span, what: String) {
        self.first.get_or_insert((span, what));
    }
}

impl Visit for Early {
    fn visit_class(&mut self, c: &Class) {
        c.decorators.visit_with(self);
        c.super_class.visit_with(self);
        match decls(c) {
            Ok(names) => self.scopes.push(names),
            Err((span, what)) => return self.found(span, what),
        }
        c.body.visit_with(self);
        self.scopes.pop();
    }

    /// A declaration or a reference: either way a name of a class around it, and an identifier
    /// (the parser lets an escape spell any character: `#\u0000`).
    fn visit_private_name(&mut self, n: &PrivateName) {
        let mut chars = n.name.chars();
        let part = |c: char| Ident::is_valid_continue(c) || c == '\u{200c}' || c == '\u{200d}';
        if !(chars.next().is_some_and(Ident::is_valid_start) && chars.all(part)) {
            return self.found(n.span, format!("`#{}` is not a valid private name", n.name.escape_debug()));
        }
        if !self.scopes.iter().any(|s| s.iter().any(|d| d.name == n.name.as_str())) {
            self.found(n.span, format!("`#{}` is not declared in an enclosing class", n.name));
        }
    }

    /// The `#` of a private name written as an escape (`\u0023x`): the parser takes it for an
    /// identifier with a `#` in it, which no identifier has.
    fn visit_ident_name(&mut self, n: &IdentName) {
        if n.sym.contains('#') {
            self.found(n.span, ESCAPED.into());
        }
    }

    fn visit_ident(&mut self, n: &Ident) {
        if n.sym.contains('#') {
            self.found(n.span, ESCAPED.into());
        }
    }

    fn visit_expr(&mut self, e: &Expr) {
        match e {
            Expr::PrivateName(n) => self.found(n.span, BARE.into()),
            Expr::Bin(b) if b.op == BinaryOp::In && matches!(&*b.left, Expr::PrivateName(_)) => {
                if let Expr::PrivateName(n) = &*b.left {
                    self.visit_private_name(n);
                }
                b.right.visit_with(self);
            }
            Expr::Unary(u) if u.op == UnaryOp::Delete && deletes_private(&u.arg) => {
                self.found(u.span, DELETE.into());
            }
            _ => e.visit_children_with(self),
        }
    }
}

/// Whether `delete e` deletes a private member: `o.#x`, `o?.#x`, in parentheses or not.
fn deletes_private(e: &Expr) -> bool {
    match unparen(e) {
        Expr::Member(m) => matches!(m.prop, MemberProp::PrivateName(_)),
        Expr::OptChain(o) => matches!(&*o.base, OptChainBase::Member(MemberExpr { prop: MemberProp::PrivateName(_), .. })),
        _ => false,
    }
}

/// The message of `delete o.#x`.
const DELETE: &str = "a private member cannot be deleted";

/// The message of a `#` written as an escape.
const ESCAPED: &str = "the `#` of a private name cannot be written as an escape";

impl Compiler {
    /// The private names a class body declares (`decls`).
    pub(super) fn private_decls(&self, c: &Class) -> R<Vec<PrivDecl>> {
        decls(c).map_err(|(span, what)| self.err(span, &what))
    }

    /// Declares the bindings of a class's private names in the class scope (the current one)
    /// and makes the names, then opens their scope; `class` is the class's name in the messages
    /// of its brands (`anonymous` without one, as V8 says). Its methods and accessors are made
    /// later (`private_method`).
    ///
    /// A class that runs at most once (in the module's own code, in no loop) keeps them in
    /// module slots: as many as it has, which its functions read directly (`GetMod`). Any other
    /// class's are cells of its scope, which its functions capture (each is a register while the
    /// class is compiled, of the 250 its function has).
    pub(super) fn declare_privates(&mut self, id: usize, decls: Vec<PrivDecl>, class: &str, span: Span) -> R<()> {
        let once = self.f().is_main() && self.f().continues.is_empty();
        let mut names: Vec<(String, Option<String>)> = Vec::new();
        for d in &decls {
            match d.kind {
                PrivKind::Field => names.push((binding("", &d.name, id), Some(format!("#{}", d.name)))),
                PrivKind::Method => names.push((binding("", &d.name, id), None)),
                PrivKind::Accessor { get, set } => {
                    if get {
                        names.push((binding("get ", &d.name, id), None));
                    }
                    if set {
                        names.push((binding("set ", &d.name, id), None));
                    }
                }
            }
        }
        for is_static in [false, true] {
            if has_brand(&decls, is_static) {
                names.push((brand(id, is_static), Some(class.to_string())));
            }
        }
        for (name, made) in names {
            if once {
                let b = Binding::Slot(self.slots.len());
                self.slots.push(name.clone());
                self.f().scopes.last_mut().unwrap().push(Local { name: name.clone(), b, ty: Ty::Dyn, ready: true, kind: Kind::Let, from: None, pred: Default::default(), inf: Default::default(), class_of: None });
            } else {
                self.f().captured.insert(name.clone());
                self.declare(&name, Ty::Dyn, Kind::Let, false, span)?;
                self.set_ready(&name);
            }
            // A name is made now; a function, when its class makes it.
            if let Some(text) = made {
                let m = self.mark();
                let t = self.alloc(1, span)?;
                self.emit(enc_abc(Op::NewPriv, t as u32, 0, 0));
                self.emit(intern(&text));
                let loc = self.resolve(&name).unwrap();
                self.store_var(loc, t)?;
                self.release(m);
            }
        }
        self.privates.push(PrivScope { id, names: decls });
        Ok(())
    }

    /// Closes the scope of the innermost class's private names.
    pub(super) fn end_privates(&mut self) {
        self.privates.pop();
    }

    /// A private method, getter or setter of the class `id`: its function, made into its binding.
    pub(super) fn private_method(&mut self, pm: &PrivateMethod, id: usize) -> R<()> {
        let m = self.mark();
        let name = pm.key.name.as_str();
        let (shown, half) = match pm.kind {
            MethodKind::Method => (format!("#{name}"), ""),
            MethodKind::Getter => (format!("get #{name}"), "get "),
            MethodKind::Setter => (format!("set #{name}"), "set "),
        };
        let home = if pm.is_static { "%shome" } else { "%home" };
        let class = super::class::FnClass { home: Some(home.into()), ..Default::default() };
        let Some(proto) = self.method(&pm.function, &shown, class)? else {
            return Err(self.err(pm.span, "a private method needs a body"));
        };
        let t = self.alloc(1, pm.span)?;
        self.closure(t, proto)?;
        let loc = self.resolve(&binding(half, name, id)).unwrap();
        self.store_var(loc, t)?;
        self.release(m);
        Ok(())
    }

    /// `R[o]` gets the brand of the class `id` (its instances' or its own): `%init`'s first step
    /// and the class's own before its static fields.
    pub(super) fn add_brand(&mut self, o: usize, id: usize, is_static: bool, span: Span) -> R<()> {
        let m = self.mark();
        let t = self.alloc(2, span)?;
        self.emit(enc_abc(Op::LoadPrim, t as u32, 0, 0));
        self.load_binding(t + 1, &brand(id, is_static))?;
        self.emit(enc_abc(Op::DefPriv, o as u32, t as u32, (t + 1) as u32));
        self.emit(PRIV_BRAND);
        self.release(m);
        Ok(())
    }

    /// The private field `p` defined on R[o], its initialiser's value or undefined.
    pub(super) fn private_field(&mut self, o: usize, p: &PrivateProp) -> R<()> {
        let r = self.private(&p.key)?;
        let m = self.mark();
        let v = self.alloc(1, p.span)?;
        match &p.value {
            Some(e) => self.expr_to_named(e, v, &r.text())?,
            None => {
                self.emit(enc_abc(Op::LoadPrim, v as u32, 0, 0));
            }
        }
        let k = self.alloc(1, p.span)?;
        self.load_binding(k, &r.binding())?;
        self.emit(enc_abc(Op::DefPriv, o as u32, v as u32, k as u32));
        self.emit(tsundere_core::interp::PRIV_FIELD);
        self.release(m);
        Ok(())
    }

    /// The declaration a reference to `#name` means: in the innermost class that declares it.
    pub(super) fn private(&self, n: &PrivateName) -> R<PrivRef> {
        for scope in self.privates.iter().rev() {
            if let Some(d) = scope.names.iter().find(|d| d.name == n.name.as_str()) {
                return Ok(PrivRef { name: d.name.clone(), class: scope.id, kind: d.kind, is_static: d.is_static, span: n.span });
            }
        }
        Err(self.err(n.span, &format!("`#{}` is not declared in an enclosing class", n.name)))
    }

    /// A private name where none may be: an early error.
    pub(super) fn bare_private(&self, n: &PrivateName) -> String {
        self.err(n.span, BARE)
    }

    /// `delete o.#x`: an early error.
    pub(super) fn delete_private(&self, span: Span) -> String {
        self.err(span, DELETE)
    }

    /// `R[dst] = R[obj].#name`. Writes `dst` last.
    pub(super) fn private_get(&mut self, dst: usize, obj: usize, n: &PrivateName) -> R<()> {
        let r = self.private(n)?;
        self.private_read(dst, obj, &r)
    }

    /// `R[dst] = R[obj].#name` for a resolved name.
    pub(super) fn private_read(&mut self, dst: usize, obj: usize, r: &PrivRef) -> R<()> {
        let m = self.mark();
        match r.kind {
            PrivKind::Field => {
                let k = self.alloc(1, r.span)?;
                self.load_binding(k, &r.binding())?;
                self.emit(enc_abc(Op::GetPriv, dst as u32, obj as u32, k as u32));
                self.cache_words();
            }
            PrivKind::Method => {
                self.brand_check(obj, r, false)?;
                self.load_binding(dst, &r.binding())?;
            }
            PrivKind::Accessor { get: true, .. } => {
                self.brand_check(obj, r, false)?;
                let w = self.window(0, Some(dst), r.span)?;
                self.load_binding(w, &binding("get ", &r.name, r.class))?;
                self.mov(w + 3, obj);
                self.emit(enc_abc(Op::CallM, w as u32, 0, 0));
                self.mov(dst, w);
            }
            PrivKind::Accessor { get: false, .. } => {
                self.brand_check(obj, r, false)?;
                self.throw_new("TypeError", &format!("'{}' was defined without a getter", r.text()), r.span)?;
                self.emit(enc_abc(Op::LoadPrim, dst as u32, 0, 0));
            }
        }
        self.release(m);
        Ok(())
    }

    /// `R[obj].#name = R[val]` for a resolved name.
    pub(super) fn private_write(&mut self, obj: usize, r: &PrivRef, val: usize) -> R<()> {
        let m = self.mark();
        match r.kind {
            PrivKind::Field => {
                let k = self.alloc(1, r.span)?;
                self.load_binding(k, &r.binding())?;
                self.emit(enc_abc(Op::SetPriv, obj as u32, val as u32, k as u32));
                self.cache_words();
            }
            PrivKind::Method => {
                self.brand_check(obj, r, true)?;
                self.throw_new("TypeError", &format!("Private method '{}' is not writable", r.text()), r.span)?;
            }
            PrivKind::Accessor { set: true, .. } => {
                self.brand_check(obj, r, true)?;
                let w = self.window(1, None, r.span)?;
                self.load_binding(w, &binding("set ", &r.name, r.class))?;
                self.mov(w + 3, obj);
                self.mov(w + 4, val);
                self.emit(enc_abc(Op::CallM, w as u32, 1, 0));
            }
            PrivKind::Accessor { set: false, .. } => {
                self.brand_check(obj, r, true)?;
                self.throw_new("TypeError", &format!("'{}' was defined without a setter", r.text()), r.span)?;
            }
        }
        self.release(m);
        Ok(())
    }

    /// `#name in right` into `dst`.
    pub(super) fn private_in(&mut self, n: &PrivateName, right: &Expr, dst: usize) -> R<()> {
        let r = self.private(n)?;
        let m = self.mark();
        let o = self.expr_any(right)?;
        let k = self.alloc(1, n.span)?;
        let key = if r.kind == PrivKind::Field { r.binding() } else { r.brand() };
        self.load_binding(k, &key)?;
        self.emit(enc_abc(Op::HasPriv, dst as u32, o as u32, k as u32));
        self.emit(intern(&r.text()));
        self.release(m);
        Ok(())
    }

    /// `CheckPriv`: R[obj] has the brand of the method or accessor `r`.
    fn brand_check(&mut self, obj: usize, r: &PrivRef, write: bool) -> R<()> {
        let m = self.mark();
        let b = self.alloc(1, r.span)?;
        self.load_binding(b, &r.brand())?;
        let mode = if r.is_static { PRIV_STATIC } else { 0 } | if write { PRIV_WRITE } else { 0 };
        self.emit(enc_abc(Op::CheckPriv, obj as u32, b as u32, mode));
        for _ in 0..3 {
            self.emit(0);
        }
        self.emit(intern(&r.text()));
        self.release(m);
        Ok(())
    }

    /// The four cache words of `GetPriv` / `SetPriv`, empty.
    fn cache_words(&mut self) {
        for _ in 0..4 {
            self.emit(0);
        }
    }

    /// `R[dst] =` the hidden binding `name` (a private name's, which its class declared).
    fn load_binding(&mut self, dst: usize, name: &str) -> R<()> {
        let loc = self.resolve(name).expect("a private name's binding, declared by its class");
        self.load_var(dst, loc)
    }
}
