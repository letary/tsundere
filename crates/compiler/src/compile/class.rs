//! Classes: declarations and expressions, the constructor and its prologue, methods, accessors,
//! static members, fields, `super`.
//!
//! A class compiles to its constructor's closure, then `Class` (the VM makes the prototype and
//! links the two, with the parent's: `interp/classes.rs`), then a `DefProp` per member on the
//! prototype or the constructor, in source order. Its bindings live in a scope of their own around
//! it: the class's own name (a constant, in its dead zone until the class is made), and the
//! hidden cells the members reach through their closures: `%home` and `%shome` (the prototype and
//! the constructor: where `super.x` looks, from the prototype of each), `%init` (the function
//! that defines the instance fields).
//!
//! Instance fields run in that function, called with the new object as `this`: at the start of a
//! base class's constructor, right after `super(...)` returns in a derived one. Where that means
//! the same, they run in the constructor's own code instead, with no call (`inline_fields`): their
//! initialisers name nothing the constructor declares (they see the class's scope, not the
//! constructor's), read neither `new.target` (undefined in a field) nor `arguments`, and a derived
//! constructor calls `super(...)` in its own code (not in an arrow function). A public field under
//! a plain name is defined by `DefField`, whose cache makes the add of every `new` after the first
//! a shape compare and a store. Static fields and
//! static blocks run in one function called with the constructor as `this` once the class is
//! made. A constructor's prologue (`ctor_prologue`) takes the new target (calling a class without
//! `new` is a TypeError there), before its parameters' defaults run; a derived one keeps it for
//! `super(...)`, whose `this` it binds (a second call is a ReferenceError), and returns `this`
//! (`ctor_ret`). The implicit constructor of a derived class without fields is never entered
//! (`FORWARD`: `new` constructs the parent); with fields it is `constructor(...args) {
//! super(...args); }` (`implicit_derived`), a rest parameter and a spread `super`.
//!
//! The members are evaluated in source order (ClassDefinitionEvaluation, ECMA-262 15.7.14): a
//! method is defined there, its computed key converted first; a field's computed key is converted
//! there too and kept in a hidden binding of its own (`%key<pos>`, `key_binding`), which the
//! field's function reads when it defines the field.
//!
//! Private names (`private.rs`) are declared once the heritage is evaluated (it is outside their
//! scope); private fields are fields, defined in order with the public ones; an instance's brand
//! (its class has private methods or accessors) is the first thing `%init` defines, so such a
//! class has an `%init` without fields too; the class's own brand comes before its static fields.
//!
//! `super(...)` in an arrow function of a derived constructor is the constructor's: the parent
//! is the prototype of the constructor (`%shome`, `SuperBase`: GetSuperConstructor), the new
//! target the constructor's (`%nt` in a cell: `Captures` sees the arrow), and `this` and `%init`
//! are reached as the arrow reaches any binding of it.
//!
//! A class of a TypeScript source or a bundler's tree lists its layout (`Proto::layout_fields`,
//! `layout_names`), each field with its kind: a typed field's (docs/language.md, "Typed fields":
//! an `f64` / `i32` field that keeps the rules, `structs::typed_field_rules`), any value for the
//! others. A typed field is defined as any field is (`DefField`, which converts its value); the
//! class's methods and constructor predict `this` to be an instance with those fields, and those
//! of the classes it extends that the module declares. One that extends nothing and whose
//! instances get nothing but those fields, each initialiser a constant, also has the values they
//! hold once defined (`Proto::layout_values`): a `new` of it may store its constructor's arguments
//! into them with no call (`fresh`, `Direct`), and its constructor defines them all at once where
//! the instance is that layout (`InitFields`, before the definitions it skips). A field whose
//! initialiser is a string literal holds undefined there, a placeholder (a layout value is no heap
//! value): each such `new` loads the string as an argument of its own, and the constructor of
//! such a class has no `InitFields`. A class that says
//! `implements Struct` is one like any other (`Struct` is an interface's name).
//!
//! Not supported (a compile error): decorators, parameter properties, `accessor` fields.

use tsundere_core::func::{CLASS, CTOR, DERIVED, FORWARD, NEW_TARGET};
use tsundere_core::interp::{DEF_GETTER, DEF_HIDDEN, DEF_NAME, DEF_SETTER, SUPER_KEY_REG};
use tsundere_core::opcode::{Op, enc_abc};
use std::collections::HashSet;
use std::rc::Rc;
use swc_common::{Span, Spanned};
use swc_ecma_ast::*;
use swc_ecma_visit::{Visit, VisitWith};

use super::assign::Key;
use super::objects::{Pending, anonymous_fn, static_key};
use super::private::has_brand;
use super::spread::{arg_slots, has_spread};
use super::scope::{Binding, Captures, Kind, Resolved};
use super::structs::Pred;
use super::typed::{Ty, ann_ty};
use super::{Body, Compiler, FnCtx, FnKind, R};

/// What a function compiled for a class knows of it (`FnCtx::class`), and a named function
/// expression's own name.
#[derive(Clone, Default)]
pub(super) struct FnClass {
    /// The hidden binding that holds the object `super.x` starts from (`%home`, `%shome`).
    pub(super) home: Option<String>,
    /// A named function expression's own name, bound inside it.
    pub(super) self_name: Option<String>,
    /// A class constructor's.
    pub(super) ctor: Option<CtorInfo>,
    /// The body reads `new.target` (`objects::fn_prologue` takes it).
    pub(super) reads_new_target: bool,
    /// What `this` is predicted to be: in the methods and the constructor of a class with fields
    /// declared with hints or types an object with them (`structs`).
    pub(super) this_pred: Pred,
    /// A constructor that defines its class's instance fields in its own code (`inline_fields`).
    pub(super) inline_init: Option<Rc<InlineInit>>,
}

/// The instance fields a constructor defines in its own code (`FnClass::inline_init`): what `%init`
/// would define, in order.
pub(super) struct InlineInit {
    /// The fields' members (`ClassProp` / `PrivateProp`), copied out of the class.
    members: Vec<ClassMember>,
    /// The class whose brand the instances get first.
    brand: Option<usize>,
    /// The fields are its layout's with the values its proto holds (`Proto::layout_values`), none
    /// a string's placeholder (`fresh::Direct::strings`): one `InitFields` defines them at once
    /// where the instance is that layout.
    direct: bool,
}

impl InlineInit {
    /// The initialisers, for the constructor's `Captures` (an arrow in one may read `this`).
    pub(super) fn values(&self) -> impl Iterator<Item = &Expr> {
        self.members.iter().filter_map(|m| match m {
            ClassMember::ClassProp(p) => p.value.as_deref(),
            ClassMember::PrivateProp(p) => p.value.as_deref(),
            _ => None,
        })
    }
}

/// An instance field, public or private.
#[derive(Clone, Copy)]
enum Field<'a> {
    Public(&'a ClassProp),
    Private(&'a PrivateProp),
}

impl<'a> Field<'a> {
    fn value(self) -> Option<&'a Expr> {
        match self {
            Field::Public(p) => p.value.as_deref(),
            Field::Private(p) => p.value.as_deref(),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct CtorInfo {
    derived: bool,
    /// The instances have fields (or a brand) to define: in `%init`, or in the constructor's own
    /// code (`FnClass::inline_init`).
    has_init: bool,
    /// The class declares no constructor.
    implicit: bool,
}

/// Counts the properties a constructor gives `this` (`this.x = ...`, each name once) in its own
/// code: the inline slots its instances get.
struct ThisWrites(HashSet<String>);

impl Visit for ThisWrites {
    fn visit_assign_expr(&mut self, n: &AssignExpr) {
        if let AssignTarget::Simple(SimpleAssignTarget::Member(m)) = &n.left
            && matches!(&*m.obj, Expr::This(_))
            && let MemberProp::Ident(id) = &m.prop
        {
            self.0.insert(id.sym.to_string());
        }
        n.visit_children_with(self);
    }
    fn visit_function(&mut self, _: &Function) {}
    fn visit_class(&mut self, _: &Class) {}
}

impl Compiler {
    // -----------------------------------------------------------------------------------------
    // The class

    /// `class A ... {}`: its binding was declared by `body` (a `let`); the class is stored in it.
    pub(super) fn class_decl(&mut self, c: &ClassDecl) -> R<()> {
        let name = c.ident.sym.as_str();
        let m = self.mark();
        match self.resolve(name) {
            Some(Resolved::Reg(r)) => self.class(&c.class, Some(name), name, r)?,
            Some(loc) => {
                let t = self.alloc(1, c.ident.span)?;
                self.class(&c.class, Some(name), name, t)?;
                self.store_var(loc, t)?;
            }
            None => unreachable!("declared by `body`"),
        }
        self.set_ready(name);
        self.release(m);
        Ok(())
    }

    /// A class expression; `name`: the binding it is defined into, for an anonymous one.
    pub(super) fn class_expr(&mut self, c: &ClassExpr, dst: usize, name: Option<&str>) -> R<()> {
        let inner = c.ident.as_ref().map(|i| i.sym.to_string());
        let shown = inner.clone().or(name.map(String::from)).unwrap_or_else(|| "<class>".into());
        self.class(&c.class, inner.as_deref(), &shown, dst)
    }

    /// The class `c` into `dst`, written last. `inner`: its own name, bound inside it; `name`: its
    /// constructor's `name`.
    fn class(&mut self, c: &Class, inner: Option<&str>, name: &str, dst: usize) -> R<()> {
        if let Some(d) = c.decorators.first() {
            return Err(self.err(d.span, "decorators are not supported yet"));
        }
        let m = self.mark();
        self.f().scopes.push(Vec::new());
        let this_pred = self.this_pred(c);
        if let Some(n) = inner {
            self.declare(n, Ty::Dyn, Kind::Const, false, c.span)?;
            let p = self.class_pred(c);
            self.set_pred(n, p);
            if let Some(l) = self.f().scopes.last_mut().and_then(|s| s.iter_mut().rev().find(|l| l.name == n)) {
                l.class_of = Some(c.span.lo);
            }
        }
        // A class's typed fields keep their rules (`structs::typed_field_rules`).
        self.typed_field_rules(c)?;
        let (fields, statics) = self.class_fields(c)?;
        let privates = self.private_decls(c)?;
        // The instances get the class's brand in `%init`, the class its own before its statics.
        let brand = has_brand(&privates, false);
        let static_brand = has_brand(&privates, true);
        let has_init = !fields.is_empty() || brand;
        let ctor = c.body.iter().find_map(|m| match m {
            ClassMember::Constructor(k) if k.body.is_some() => Some(k),
            _ => None,
        });
        let inline = has_init && inlinable(&fields, ctor, c.super_class.is_some());
        let mut hidden: Vec<String> = ["%home", "%shome"].map(String::from).into();
        if has_init && !inline {
            hidden.push("%init".into());
        }
        hidden.extend(computed_fields(c).map(key_binding));
        for name in &hidden {
            self.f().captured.insert(name.clone());
            self.declare(name, Ty::Dyn, Kind::Let, false, c.span)?;
            self.set_ready(name);
        }
        let derived = c.super_class.is_some();
        // A class's layout (docs/objects.md, "Class layouts"), which `new` gives an instance at
        // once: a TypeScript source's and a bundler's tree's classes only (JavaScript text keeps its
        // fields absent until they are defined). With the values its fields hold once defined, for
        // one that extends nothing whose instances get nothing but these fields, each initialiser
        // a constant (`fresh::Direct`): a `new` of it may store its constructor's arguments into
        // them with no call (`fresh`), and its constructor defines them at once (`InitFields`). An
        // initialiser `undefined` by name is the global's only where no binding of that name is
        // in scope here (`Direct::names_undefined`); where one is, the class is no `Direct`, and a
        // `new` of it compiled later is the `new` as written (`new_struct_site`).
        let layout = (self.infer_on && layout_names(c).0.len() <= tsundere_core::func::MAX_LAYOUT_FIELDS).then(|| layout_names(c).0);
        if self.structs.dense_callees.direct.get(&c.span.lo).is_some_and(|d| d.names_undefined) && self.find("undefined").is_some() {
            self.structs.dense_callees.direct.remove(&c.span.lo);
        }
        let direct = layout.is_some() && !derived && self.structs.dense_callees.direct.contains_key(&c.span.lo);
        // `InitFields` writes the layout's values, which hold a placeholder for a string field
        // (`Direct::strings`): such a class's constructor defines its fields as written.
        let init_fields = direct && self.structs.dense_callees.direct[&c.span.lo].strings.is_empty();
        let heritage = self.alloc(1, c.span)?;
        if let Some(h) = &c.super_class {
            self.expr_to(h, heritage)?;
        }
        let id = self.classes;
        self.classes += 1;
        self.declare_privates(id, privates, inner.unwrap_or("anonymous"), c.span)?;
        // The constructor, then the class: F and its prototype in two registers.
        let f = self.alloc(2, c.span)?;
        let info = CtorInfo { derived, has_init, implicit: ctor.is_none() };
        let init = inline.then(|| {
            let members = fields
                .iter()
                .map(|f| match *f {
                    Field::Public(p) => ClassMember::ClassProp(p.clone()),
                    Field::Private(p) => ClassMember::PrivateProp(p.clone()),
                })
                .collect();
            Rc::new(InlineInit { members, brand: brand.then_some(id), direct: init_fields })
        });
        let proto = self.constructor(ctor, name, info, this_pred, init, c.span)?;
        // The layout's fields, each with its kind: a typed field's that keeps its contract
        // (docs/language.md, "Typed fields"), any value for the others.
        if let Some(names) = layout {
            let kinds = self.structs.field_kinds.get(&c.span.lo);
            let kind = |n: &str| kinds.and_then(|k| k.iter().find(|(m, _)| m == n)).map_or(tsundere_core::Ty::Dyn, |(_, t)| t.to_vm());
            self.protos[proto].layout_fields = names.iter().map(|n| (tsundere_core::build::intern(n), kind(n))).collect();
            if direct {
                let d = &self.structs.dense_callees.direct[&c.span.lo];
                debug_assert!(d.fields.iter().map(|f| &f.0).eq(names.iter()));
                self.protos[proto].layout_values = d.values.clone().into_boxed_slice();
                self.struct_ctors.insert(c.span.lo, proto);
            }
        }
        self.closure(f, proto)?;
        let members = c.body.iter().filter(|m| matches!(m, ClassMember::Method(cm) if !cm.is_static)).count() + 1;
        // The properties its instances get: its fields, and what its constructor assigns to `this`
        // (a name of a field once).
        let mut own = fields.len() + brand as usize;
        if let Some(body) = ctor.and_then(|k| k.body.as_ref()) {
            let mut w = ThisWrites(HashSet::new());
            body.visit_with(&mut w);
            let named = |n: &String| fields.iter().any(|f| matches!(f, Field::Public(p) if static_key(&p.key).is_some_and(|(_, t)| t == *n)));
            own += w.0.iter().filter(|n| !named(n)).count();
        }
        self.emit(enc_abc(Op::Class, f as u32, heritage as u32, members.min(60) as u32));
        self.emit(derived as u32 | (own.min(255) as u32) << 8);
        self.store_hidden("%home", f + 1)?;
        self.store_hidden("%shome", f)?;
        for member in &c.body {
            match member {
                ClassMember::Method(cm) => self.class_method(cm, f, this_pred)?,
                ClassMember::PrivateMethod(pm) => self.private_method(pm, id)?,
                ClassMember::ClassProp(p) if is_computed_field(p) => self.field_key(p)?,
                _ => {}
            }
        }
        if has_init && !inline {
            let init = self.fields_fn(&fields, brand.then_some(id), this_pred, c.span)?;
            let t = self.alloc(1, c.span)?;
            self.closure(t, init)?;
            self.store_hidden("%init", t)?;
            self.release(t);
        }
        if let Some(n) = inner {
            self.set_ready(n);
            let loc = self.resolve(n).unwrap();
            self.store_var(loc, f)?;
        }
        if static_brand {
            self.add_brand(f, id, true, c.span)?;
        }
        if !statics.is_empty() {
            let sinit = self.statics_fn(&statics, c.span)?;
            let w = self.alloc(4, c.span)?;
            self.closure(w, sinit)?;
            self.mov(w + 3, f);
            self.emit(enc_abc(Op::CallM, w as u32, 0, 0));
        }
        self.end_privates();
        self.mov(dst, f);
        self.f().scopes.pop();
        self.release(m);
        Ok(())
    }

    /// Stores R[src] in the hidden binding `name` of the class scope.
    fn store_hidden(&mut self, name: &str, src: usize) -> R<()> {
        let loc = self.resolve(name).unwrap();
        self.store_var(loc, src)
    }

    /// The class's instance fields (public and private) and its static fields and blocks, in
    /// order; rejects the members that are not supported.
    fn class_fields<'a>(&self, c: &'a Class) -> R<(Vec<Field<'a>>, Vec<&'a ClassMember>)> {
        let mut fields = Vec::new();
        let mut statics = Vec::new();
        for member in &c.body {
            match member {
                ClassMember::ClassProp(p) if p.declare || p.is_abstract => {}
                ClassMember::ClassProp(p) => {
                    if let Some(d) = p.decorators.first() {
                        return Err(self.err(d.span, "decorators are not supported yet"));
                    }
                    // An instance's field declared `f64` / `i32` is a typed field (docs/language.md,
                    // "Typed fields"); a static one is not supported.
                    if ann_ty(p.type_ann.as_deref()) != Ty::Dyn && p.is_static {
                        return Err(self.err(p.span, "typed fields are not supported yet: a static field is dynamic"));
                    }
                    if p.is_static { statics.push(member) } else { fields.push(Field::Public(p)) }
                }
                ClassMember::PrivateProp(p) => {
                    if let Some(d) = p.decorators.first() {
                        return Err(self.err(d.span, "decorators are not supported yet"));
                    }
                    if ann_ty(p.type_ann.as_deref()) != Ty::Dyn {
                        return Err(self.err(p.span, "typed fields are not supported yet: a field is dynamic"));
                    }
                    if p.is_static { statics.push(member) } else { fields.push(Field::Private(p)) }
                }
                ClassMember::StaticBlock(_) => statics.push(member),
                ClassMember::AutoAccessor(a) => return Err(self.err(a.span, "`accessor` fields are not supported yet")),
                ClassMember::Method(ClassMethod { function, .. }) | ClassMember::PrivateMethod(PrivateMethod { function, .. }) => {
                    if let Some(d) = function.decorators.first() {
                        return Err(self.err(d.span, "decorators are not supported yet"));
                    }
                }
                ClassMember::Constructor(_) | ClassMember::TsIndexSignature(_) | ClassMember::Empty(_) => {}
            }
        }
        Ok((fields, statics))
    }

    /// A method, getter or setter defined on the prototype (R[f + 1]) or, static, the
    /// constructor (R[f]): hidden, its key converted before it is made.
    fn class_method(&mut self, cm: &ClassMethod, f: usize, this_pred: Pred) -> R<()> {
        if cm.function.body.is_none() {
            return Ok(());
        }
        let m = self.mark();
        let (key, text) = self.prop_key(&cm.key)?;
        let base = text.clone().unwrap_or_else(|| "<method>".into());
        let (mode, name) = match cm.kind {
            MethodKind::Method => (0, base),
            MethodKind::Getter => (DEF_GETTER, format!("get {base}")),
            MethodKind::Setter => (DEF_SETTER, format!("set {base}")),
        };
        let home = if cm.is_static { "%shome" } else { "%home" };
        let this_pred = if cm.is_static { Pred::None } else { this_pred };
        let proto = self.method(&cm.function, &name, FnClass { home: Some(home.into()), this_pred, ..FnClass::default() })?.unwrap();
        self.note_member_proto(cm.function.span.lo, proto);
        let t = self.alloc(1, cm.span)?;
        self.closure(t, proto)?;
        let named = if text.is_none() && cm.kind == MethodKind::Method { DEF_NAME } else { 0 };
        let target = if cm.is_static { f } else { f + 1 };
        self.def_prop(target, t, mode | DEF_HIDDEN | named, key);
        self.release(m);
        Ok(())
    }

    // -----------------------------------------------------------------------------------------
    // The constructor

    /// The constructor's function: the class's own, or the implicit one.
    fn constructor(&mut self, k: Option<&Constructor>, name: &str, info: CtorInfo, this_pred: Pred, init: Option<Rc<InlineInit>>, span: Span) -> R<usize> {
        let class = FnClass { home: Some("%home".into()), ctor: Some(info), this_pred, inline_init: init, ..FnClass::default() };
        self.pending = Some(Pending { class });
        let Some(k) = k else {
            if info.derived && info.has_init {
                let (params, body) = implicit_derived(span);
                return self.function(name, FnKind::Ctor, &params, Body::Block(&body), span, None);
            }
            return self.function(name, FnKind::Ctor, &[], Body::Block(&[]), span, None);
        };
        let mut params = Vec::new();
        for p in &k.params {
            match p {
                ParamOrTsParamProp::Param(p) if !p.decorators.is_empty() => {
                    return Err(self.err(p.span, "decorators are not supported yet"));
                }
                ParamOrTsParamProp::Param(p) => params.push(p.pat.clone()),
                ParamOrTsParamProp::TsParamProp(p) => return Err(self.err(p.span, "parameter properties are not supported yet")),
            }
        }
        // `new` passes anything: its typed parameters are gates at its entry, as a method's are
        // (`objects::gated`), after the new target is taken (`ctor_entry`).
        let sig = self.sig_of(&params, None, k.span.lo);
        let sig = self.gated(sig, false, k.span)?;
        let body = k.body.as_ref().unwrap();
        self.function(name, FnKind::Ctor, &params, Body::Block(&body.stmts), k.span, sig.as_ref())
    }

    /// The first instructions of a class constructor: its kind of function and the new target (a
    /// call without `new` throws). The new target is the VM's until the constructor's first
    /// instruction takes it (`NewTarget`), so nothing that can run JS (a parameter's gate) comes
    /// before. Taken once: from `params` when gates follow, else from `ctor_prologue`.
    pub(super) fn ctor_entry(&mut self, span: Span) -> R<()> {
        if self.f().scopes[0].iter().any(|l| l.name == "%nt") {
            return Ok(());
        }
        let info = self.f().class.as_ref().and_then(|c| c.ctor).expect("a constructor's class");
        let mut flags = CTOR | CLASS | NEW_TARGET;
        if info.derived {
            flags |= DERIVED;
            if info.implicit && !info.has_init {
                flags |= FORWARD;
            }
        }
        self.f().flags = flags;
        self.take_new_target(true, span)
    }

    /// What a class constructor does before its body (`fn_prologue`): `ctor_entry`, then a base
    /// class's fields.
    pub(super) fn ctor_prologue(&mut self, span: Span) -> R<()> {
        self.ctor_entry(span)?;
        let info = self.f().class.as_ref().and_then(|c| c.ctor).expect("a constructor's class");
        if !info.derived && info.has_init {
            self.call_init(span)?;
        }
        Ok(())
    }

    /// The instance fields: `%init` called with `this`, or (`FnClass::inline_init`) defined here, in
    /// the constructor's own code, as `%init` would define them.
    fn call_init(&mut self, span: Span) -> R<()> {
        let init = self.this_fn().class.as_ref().and_then(|c| c.inline_init.clone());
        if let Some(init) = init {
            return self.inline_fields(&init, span);
        }
        let m = self.mark();
        let w = self.alloc(4, span)?;
        let init = self.resolve("%init").unwrap();
        self.load_var(w, init)?;
        self.this_to(w + 3, span)?;
        self.emit(enc_abc(Op::CallM, w as u32, 0, 0));
        self.release(m);
        Ok(())
    }

    /// `this = R[src]` in a derived constructor, which must not have bound it yet.
    fn bind_this(&mut self, src: usize, span: Span) -> R<()> {
        let m = self.mark();
        let loc = self.resolve("this").unwrap();
        let t = self.alloc(1, span)?;
        self.load_var(t, loc)?;
        self.emit(enc_abc(Op::CheckThis, t as u32, 0, 1));
        self.store_var(loc, src)?;
        self.release(m);
        Ok(())
    }

    /// Whether the function being compiled is a derived constructor, whose `Ret` is checked
    /// (`ctor_ret`).
    pub(super) fn ctor_returns_checked(&self) -> bool {
        let f = self.fns.last().unwrap();
        f.kind == FnKind::Ctor && f.class.as_ref().and_then(|c| c.ctor).is_some_and(|i| i.derived)
    }

    /// Before a `Ret` of R[r] (`stmt::ret`): a derived constructor returns `this` for undefined.
    pub(super) fn ctor_ret(&mut self, r: usize) {
        if !self.ctor_returns_checked() {
            return;
        }
        let f = self.fns.last().unwrap();
        let cell = f.scopes[0].iter().any(|l| l.name == "this" && l.b == Binding::Cell(0));
        self.emit(enc_abc(Op::DerivedRet, r as u32, 0, cell as u32));
    }

    /// The function whose `this` this code sees, when it is a derived constructor's.
    fn derived_ctor(&self) -> Option<CtorInfo> {
        self.this_fn().class.as_ref().and_then(|c| c.ctor).filter(|i| i.derived)
    }

    /// Whether `this` may not be bound yet where this code runs (`objects::this_to`).
    pub(super) fn this_may_be_unbound(&self) -> bool {
        self.derived_ctor().is_some()
    }

    // -----------------------------------------------------------------------------------------
    // `super`

    /// `super(...args)` in a derived constructor (or an arrow function in one): the parent
    /// constructed with the constructor's new target, its result bound to `this`, then the
    /// fields (ECMA-262 13.3.7.1, SuperCall).
    pub(super) fn super_call(&mut self, c: &CallExpr, dst: Option<usize>) -> R<()> {
        let Some(info) = self.derived_ctor() else {
            return Err(self.err(c.span, "'super' keyword unexpected here: `super(...)` is only valid in a derived class's constructor"));
        };
        let m = self.mark();
        let save = self.alloc(1, c.span)?;
        let w = self.window(arg_slots(&c.args), None, c.span)?;
        if self.f().kind == FnKind::Arrow {
            // The constructor is `%shome`; its prototype is the parent.
            let ctor = self.resolve("%shome").unwrap();
            self.load_var(w, ctor)?;
            self.emit(enc_abc(Op::SuperBase, w as u32, w as u32, 0));
        } else {
            self.emit(enc_abc(Op::LoadCallee, w as u32, 0, 1));
        }
        let nt = self.resolve("%nt").unwrap();
        self.load_var(w + 3, nt)?;
        if has_spread(&c.args) {
            self.spread_args(&c.args, w, c.span)?;
            self.emit(enc_abc(Op::NewSpread, w as u32, 0, save as u32));
            self.emit(enc_abc(Op::NewEnd, w as u32, 0, save as u32));
        } else {
            for (i, arg) in c.args.iter().enumerate() {
                self.expr_to(&arg.expr, w + 4 + i)?;
            }
            self.construct(w, c.args.len(), save);
        }
        self.bind_this(save, c.span)?;
        if info.has_init {
            self.call_init(c.span)?;
        }
        if let Some(d) = dst {
            self.mov(d, save);
        }
        self.release(m);
        Ok(())
    }

    /// `dst = super.x` / `super[k]`: from the prototype of the home object, with `this` as the
    /// receiver.
    pub(super) fn super_prop(&mut self, sp: &SuperPropExpr, dst: usize) -> R<()> {
        let m = self.mark();
        let this = self.alloc(1, sp.span)?;
        self.this_to(this, sp.span)?;
        self.super_get(sp, dst, this)?;
        self.release(m);
        Ok(())
    }

    /// `super.m(...)`: the callee into R[w], `this` into R[w + 3] (the receiver).
    pub(super) fn super_method(&mut self, sp: &SuperPropExpr, w: usize) -> R<()> {
        self.this_to(w + 3, sp.span)?;
        let m = self.mark();
        self.super_get(sp, w, w + 3)?;
        self.release(m);
        Ok(())
    }

    /// `GetSuper dst home this` + key. The caller owns the mark.
    fn super_get(&mut self, sp: &SuperPropExpr, dst: usize, this: usize) -> R<()> {
        let h = self.alloc(1, sp.span)?;
        self.load_home(h, sp.span)?;
        let key = match &sp.prop {
            SuperProp::Ident(id) => tsundere_core::build::intern(id.sym.as_str()),
            SuperProp::Computed(c) => SUPER_KEY_REG | self.expr_any(&c.expr)? as u32,
        };
        self.emit(enc_abc(Op::GetSuper, dst as u32, h as u32, this as u32));
        self.emit(key);
        Ok(())
    }

    /// R[dst] = the home object of the method whose `super` this code sees: a class's prototype
    /// or constructor, an object literal (`objects::object_lit`). `super` anywhere else is an
    /// early error.
    fn load_home(&mut self, dst: usize, span: Span) -> R<()> {
        let home = self.this_fn().class.as_ref().and_then(|c| c.home.clone());
        let Some(loc) = home.and_then(|h| self.resolve(&h)) else {
            return Err(self.err(span, "'super' keyword unexpected here"));
        };
        self.load_var(dst, loc)
    }

    /// Where a write to `super.x` / `super[k]` goes, as `assign::member_place` gives a member's:
    /// `this` (checked), the key evaluated (not converted), then the base, the home object's
    /// prototype now (MakeSuperPropertyReference, ECMA-262 13.3.7.3). The place's register is the
    /// base; `GetRecv` converts a key register in place, so a read and the write after it
    /// convert it once. The caller owns the mark.
    pub(super) fn super_place(&mut self, sp: &SuperPropExpr) -> R<(usize, Key)> {
        let this = self.alloc(1, sp.span)?;
        self.this_to(this, sp.span)?;
        let word = match &sp.prop {
            SuperProp::Ident(id) => tsundere_core::build::intern(id.sym.as_str()),
            SuperProp::Computed(c) => {
                let k = self.alloc(1, c.span)?;
                self.expr_to(&c.expr, k)?;
                SUPER_KEY_REG | k as u32
            }
        };
        let base = self.alloc(1, sp.span)?;
        self.load_home(base, sp.span)?;
        self.emit(enc_abc(Op::SuperBase, base as u32, base as u32, 0));
        Ok((base, Key::Super { this, word }))
    }

    /// `delete super.x` / `delete super[k]`: the reference is made (`this` checked, the key
    /// evaluated but not converted), then it is a ReferenceError (ECMA-262 13.5.1.2).
    pub(super) fn super_delete(&mut self, sp: &SuperPropExpr, dst: usize) -> R<()> {
        let m = self.mark();
        let this = self.alloc(1, sp.span)?;
        self.this_to(this, sp.span)?;
        if let SuperProp::Computed(c) = &sp.prop {
            self.discard(&c.expr)?;
        }
        self.load_home(this, sp.span)?;
        self.throw_new("ReferenceError", "Unsupported reference to 'super'", sp.span)?;
        self.emit(enc_abc(Op::LoadPrim, dst as u32, 0, 0));
        self.release(m);
        Ok(())
    }

    // -----------------------------------------------------------------------------------------
    // The functions a class runs its fields in

    /// A function the compiler makes (no parameters, `this` from its caller) whose body `emit`
    /// compiles; `exprs` and `blocks` are the code in it, for `Captures`.
    #[allow(clippy::too_many_arguments)]
    fn synth_fn(&mut self, name: &str, home: &str, this_pred: Pred, exprs: &[&Expr], blocks: &[&[Stmt]], span: Span, emit: impl FnOnce(&mut Self) -> R<()>) -> R<usize> {
        let mut f = FnCtx::new(name, FnKind::Method, span);
        f.synthetic = true;
        f.scopes.push(Vec::new());
        for e in exprs {
            f.captured.extend(Captures::of(&[], &Body::Expr(e)));
        }
        for b in blocks {
            f.captured.extend(Captures::of(&[], &Body::Block(b)));
        }
        self.pending = Some(Pending { class: FnClass { home: Some(home.into()), this_pred, ..FnClass::default() } });
        self.fns.push(f);
        self.declare_this(&Body::Block(&[]), span)?;
        self.box_params(span)?;
        emit(self)?;
        self.finish_fn(span)
    }

    /// `%init`: the brand of the class `brand` names, if it has one, then each instance field
    /// defined on `this`, in order (undefined without an initialiser).
    fn fields_fn(&mut self, fields: &[Field], brand: Option<usize>, this_pred: Pred, span: Span) -> R<usize> {
        let exprs: Vec<&Expr> = fields.iter().filter_map(|f| f.value()).collect();
        self.synth_fn("<init>", "%home", this_pred, &exprs, &[], span, |c| {
            let o = c.alloc(1, span)?;
            c.this_to(o, span)?;
            if let Some(id) = brand {
                c.add_brand(o, id, false, span)?;
            }
            for f in fields {
                match *f {
                    Field::Public(p) => c.field(o, p, true)?,
                    Field::Private(p) => c.private_field(o, p)?,
                }
            }
            Ok(())
        })
    }

    /// The instance fields defined in the constructor's own code (`FnClass::inline_init`), as
    /// `fields_fn` defines them: the brand, then each field on `this`, in order. A class whose
    /// fields' values its proto holds (`InlineInit::direct`) first tries them all at once:
    /// `InitFields`, which skips the definitions where the instance is the class's layout.
    fn inline_fields(&mut self, init: &InlineInit, span: Span) -> R<()> {
        let m = self.mark();
        let o = self.alloc(1, span)?;
        self.this_to(o, span)?;
        if let Some(id) = init.brand {
            self.add_brand(o, id, false, span)?;
        }
        let skip = init.direct.then(|| {
            let at = self.emit(enc_abc(Op::InitFields, o as u32, 0, 0));
            self.emit(0);
            at
        });
        for member in &init.members {
            match member {
                ClassMember::ClassProp(p) => self.field(o, p, true)?,
                ClassMember::PrivateProp(p) => self.private_field(o, p)?,
                _ => unreachable!("a field's member"),
            }
        }
        if let Some(at) = skip {
            let here = self.here();
            self.patch(super::Patch::Aux(at), here)?;
        }
        self.release(m);
        Ok(())
    }

    /// A field's computed key, converted where the class is evaluated (ClassFieldDefinitionEvaluation)
    /// and kept in its hidden binding.
    fn field_key(&mut self, p: &ClassProp) -> R<()> {
        let PropName::Computed(k) = &p.key else { unreachable!("a computed field") };
        let m = self.mark();
        let t = self.alloc(1, k.span)?;
        self.expr_to(&k.expr, t)?;
        self.emit(enc_abc(Op::ToKey, t as u32, t as u32, 0));
        self.store_hidden(&key_binding(p), t)?;
        self.release(m);
        Ok(())
    }

    /// One field defined on R[o] (DefineField): under its name, or under the key its hidden
    /// binding holds; an anonymous function as the value is named after the key. An instance's
    /// field under a name is `DefField` (cached), any other `DefProp`.
    fn field(&mut self, o: usize, p: &ClassProp, instance: bool) -> R<()> {
        let m = self.mark();
        let (key, text) = match static_key(&p.key) {
            Some((atom, text)) => (atom, Some(text)),
            None => {
                let k = self.alloc(1, p.key.span())?;
                let loc = self.resolve(&key_binding(p)).unwrap();
                self.load_var(k, loc)?;
                (SUPER_KEY_REG | k as u32, None)
            }
        };
        let v = self.alloc(1, p.span)?;
        let mut mode = 0;
        match (&p.value, &text) {
            // An instance field's literal of the type the field is declared with, in that type's
            // layout (`objects::object_lit_in`).
            (Some(e), Some(text)) => match instance.then(|| self.field_literal(text, e, p.type_ann.as_deref())).flatten() {
                Some((o, place)) => self.object_lit_in(o, v, Some(place))?,
                None => self.expr_to_named(e, v, text)?,
            },
            (Some(e), None) => {
                self.expr_to(e, v)?;
                if anonymous_fn(e) {
                    mode = DEF_NAME;
                }
            }
            (None, _) => {
                self.emit(enc_abc(Op::LoadPrim, v as u32, 0, 0));
            }
        }
        // A field declared `f64[]` / `i32[]` makes the array it starts with dense.
        if let Some(text) = &text
            && instance
        {
            if let Some(e) = &p.value {
                let kind = self.dense_member(&Expr::This(ThisExpr { span: p.span }), text);
                if kind.is_some() {
                    self.check_dense_literal(e)?;
                }
                self.dense_store(v, kind);
            }
        }
        if instance && text.is_some() && mode == 0 {
            self.emit(enc_abc(Op::DefField, o as u32, v as u32, 0));
            self.emit(key);
            for _ in 0..5 {
                self.emit(0);
            }
        } else {
            self.def_prop(o, v, mode, key);
        }
        self.release(m);
        Ok(())
    }

    /// The static fields and blocks, in order, run with the constructor as `this`.
    fn statics_fn(&mut self, statics: &[&ClassMember], span: Span) -> R<usize> {
        let exprs: Vec<&Expr> = statics
            .iter()
            .filter_map(|m| match m {
                ClassMember::ClassProp(p) => p.value.as_deref(),
                ClassMember::PrivateProp(p) => p.value.as_deref(),
                _ => None,
            })
            .collect();
        let blocks: Vec<&[Stmt]> = statics
            .iter()
            .filter_map(|m| match m {
                ClassMember::StaticBlock(b) => Some(&b.body.stmts[..]),
                _ => None,
            })
            .collect();
        self.synth_fn("<static>", "%shome", Pred::None, &exprs, &blocks, span, |c| {
            let o = c.alloc(1, span)?;
            c.this_to(o, span)?;
            for m in statics {
                match m {
                    ClassMember::ClassProp(p) => c.field(o, p, false)?,
                    ClassMember::PrivateProp(p) => c.private_field(o, p)?,
                    ClassMember::StaticBlock(b) => c.scoped(&b.body.stmts)?,
                    _ => unreachable!(),
                }
            }
            Ok(())
        })
    }
}

/// The names of a class's layout (docs/objects.md, "Class layouts"), in the order a `new` makes
/// them when nothing else adds a property in between: its public instance fields under plain
/// names, in order, up to the first under a computed name (one is defined where it stands: those
/// after it keep their place behind it); then, when every field is in (the second result), the
/// properties its constructor's own statements assign to `this` (`this.x = v;`), in order. Each
/// name once, never `__proto__`.
pub(in crate::compile) fn layout_names(c: &Class) -> (Vec<String>, bool) {
    let mut names: Vec<String> = Vec::new();
    let mut whole = true;
    for m in &c.body {
        let ClassMember::ClassProp(p) = m else { continue };
        if p.is_static || p.declare || p.is_abstract {
            continue;
        }
        let name = match &p.key {
            PropName::Ident(i) => i.sym.as_str(),
            PropName::Str(s) => match s.value.as_str() {
                Some(s) => s,
                None => {
                    whole = false;
                    break;
                }
            },
            _ => {
                whole = false;
                break;
            }
        };
        if name != "__proto__" && !names.iter().any(|n| n == name) {
            names.push(name.to_string());
        }
    }
    // What the constructor assigns comes after every field: only when all of them are in.
    let ctor = c.body.iter().find_map(|m| match m {
        ClassMember::Constructor(k) => k.body.as_ref(),
        _ => None,
    });
    if whole && let Some(body) = ctor {
        for s in &body.stmts {
            let Stmt::Expr(e) = s else { continue };
            let Expr::Assign(a) = &*e.expr else { continue };
            if a.op != AssignOp::Assign {
                continue;
            }
            let AssignTarget::Simple(SimpleAssignTarget::Member(m)) = &a.left else { continue };
            let (Expr::This(_), MemberProp::Ident(prop)) = (&*m.obj, &m.prop) else { continue };
            let name = prop.sym.as_str();
            if name != "__proto__" && !names.iter().any(|n| n == name) {
                names.push(name.to_string());
            }
        }
    }
    (names, whole)
}

/// Whether the instance fields can be defined by the constructor's own code instead of `%init`'s
/// (`inline_fields`), with the same meaning: no initialiser names anything the constructor
/// declares, anywhere in it (an initialiser sees the class's scope, the constructor's code its own
/// as well), nor `arguments`, nor reads `new.target` (undefined in a field), nor calls `super(...)`
/// (an early error there, which only `%init` reports); and a derived
/// constructor calls `super(...)` in its own code, after which the fields run, not in an arrow
/// function. Each test is by name and conservative: an initialiser that fails one runs in `%init`.
fn inlinable(fields: &[Field], ctor: Option<&Constructor>, derived: bool) -> bool {
    let mut used = Names::default();
    for e in fields.iter().filter_map(|f| f.value()) {
        e.visit_with(&mut used);
    }
    if used.meta || used.super_call || used.names.contains("arguments") {
        return false;
    }
    let Some(k) = ctor else { return true };
    let mut declared = Declared(HashSet::new());
    k.params.visit_with(&mut declared);
    k.body.visit_with(&mut declared);
    if used.names.iter().any(|n| declared.0.contains(n)) {
        return false;
    }
    let mut supers = SuperInArrow { arrows: 0, found: false };
    k.body.visit_with(&mut supers);
    !(derived && supers.found)
}

/// Every identifier an expression mentions, and whether it reads `new.target` (or any meta
/// property) or calls `super(...)` (an early error in a field, which `%init` reports), at any
/// depth.
#[derive(Default)]
struct Names {
    names: HashSet<String>,
    meta: bool,
    super_call: bool,
}

impl Visit for Names {
    fn visit_ident(&mut self, id: &Ident) {
        self.names.insert(id.sym.to_string());
    }
    fn visit_meta_prop_expr(&mut self, _: &MetaPropExpr) {
        self.meta = true;
    }
    fn visit_call_expr(&mut self, c: &CallExpr) {
        self.super_call |= matches!(c.callee, Callee::Super(_));
        c.visit_children_with(self);
    }
}

/// Every name a function declares, at any depth: its parameters, its variables, functions and
/// classes, a nested function's own.
struct Declared(HashSet<String>);

impl Visit for Declared {
    fn visit_binding_ident(&mut self, b: &BindingIdent) {
        self.0.insert(b.id.sym.to_string());
    }
    fn visit_fn_decl(&mut self, d: &FnDecl) {
        self.0.insert(d.ident.sym.to_string());
        d.visit_children_with(self);
    }
    fn visit_class_decl(&mut self, d: &ClassDecl) {
        self.0.insert(d.ident.sym.to_string());
        d.visit_children_with(self);
    }
    fn visit_fn_expr(&mut self, f: &FnExpr) {
        if let Some(id) = &f.ident {
            self.0.insert(id.sym.to_string());
        }
        f.visit_children_with(self);
    }
    fn visit_class_expr(&mut self, c: &ClassExpr) {
        if let Some(id) = &c.ident {
            self.0.insert(id.sym.to_string());
        }
        c.visit_children_with(self);
    }
}

/// Whether a constructor's body calls `super(...)` inside an arrow function.
struct SuperInArrow {
    arrows: usize,
    found: bool,
}

impl Visit for SuperInArrow {
    fn visit_arrow_expr(&mut self, a: &ArrowExpr) {
        self.arrows += 1;
        a.visit_children_with(self);
        self.arrows -= 1;
    }
    fn visit_call_expr(&mut self, c: &CallExpr) {
        if matches!(c.callee, Callee::Super(_)) && self.arrows > 0 {
            self.found = true;
        }
        c.visit_children_with(self);
    }
    fn visit_function(&mut self, _: &Function) {}
    fn visit_class(&mut self, _: &Class) {}
}

/// A field that is defined (not a TypeScript declaration) under a computed key.
fn is_computed_field(p: &ClassProp) -> bool {
    !p.declare && !p.is_abstract && matches!(p.key, PropName::Computed(_))
}

/// The class's fields with computed keys, static or not, in order.
fn computed_fields(c: &Class) -> impl Iterator<Item = &ClassProp> {
    c.body.iter().filter_map(|m| match m {
        ClassMember::ClassProp(p) if is_computed_field(p) => Some(p),
        _ => None,
    })
}

/// The hidden binding of a computed field's key, named after where the key is in the source.
fn key_binding(p: &ClassProp) -> String {
    format!("%key{}", p.key.span().lo.0)
}

/// The implicit constructor of a derived class with fields, `constructor(...args) {
/// super(...args); }`, as the parser would give it: a rest parameter and a spread `super` call.
/// The parameter's name cannot be written in a program.
fn implicit_derived(span: Span) -> (Vec<Pat>, Vec<Stmt>) {
    let args = Ident::new_no_ctxt("%args".into(), span);
    let rest = Pat::Rest(RestPat {
        span,
        dot3_token: span,
        arg: Box::new(Pat::Ident(BindingIdent { id: args.clone(), type_ann: None })),
        type_ann: None,
    });
    let call = Expr::Call(CallExpr {
        span,
        ctxt: Default::default(),
        callee: Callee::Super(Super { span }),
        args: vec![ExprOrSpread { spread: Some(span), expr: Box::new(Expr::Ident(args)) }],
        type_args: None,
    });
    (vec![rest], vec![Stmt::Expr(ExprStmt { span, expr: Box::new(call) })])
}
