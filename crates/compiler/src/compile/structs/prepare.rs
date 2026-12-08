//! What a compile knows before it compiles: the module's struct classes, the hints of its
//! annotations (a script's own: a bundler's tree brings a table) and of the table, the helpers.

use super::*;

/// A class of the module, at any depth: what the struct table needs of it.
pub(super) struct Found {
    pos: BytePos,
    /// Its declaration's name (a type name the annotations can use).
    name: Option<String>,
    implements: bool,
    /// Its instance fields as written, with a plain name, and their kinds.
    written: Vec<(String, Option<Ty>)>,
    /// Its instance fields with a plain name and a type annotation (for their hints).
    typed: Vec<(String, TsType)>,
    methods: HashMap<String, BytePos>,
    /// Its instance methods' results declared `f64` / `i32`, by where each function starts.
    results: Vec<(BytePos, Ty)>,
}

pub(super) struct Classes(Vec<Found>);

impl Classes {
    fn found(&mut self, c: &Class, name: Option<String>) {
        let written = written_fields(c).into_iter().filter_map(|(n, t, _)| Some((n?, (t != Ty::Dyn).then_some(t)))).collect();
        let typed = c
            .body
            .iter()
            .filter_map(|m| match m {
                ClassMember::ClassProp(p) if !p.is_static && !p.is_abstract => match (&p.key, &p.type_ann) {
                    (PropName::Ident(id), Some(t)) => Some((id.sym.to_string(), (*t.type_ann).clone())),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        let methods = c
            .body
            .iter()
            .filter_map(|m| match m {
                ClassMember::Method(m) if !m.is_static && m.kind == MethodKind::Method => match &m.key {
                    PropName::Ident(id) => Some((id.sym.to_string(), m.function.span.lo)),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        let results = c
            .body
            .iter()
            .filter_map(|m| match m {
                ClassMember::Method(m) if !m.is_static && m.kind == MethodKind::Method => Some((m.function.span.lo, ann_ty(m.function.return_type.as_deref()))),
                _ => None,
            })
            .filter(|(_, t)| *t != Ty::Dyn)
            .collect();
        self.0.push(Found { pos: c.span.lo, name, implements: implements_struct(c), written, typed, methods, results });
    }
}

impl Visit for Classes {
    fn visit_class_decl(&mut self, d: &ClassDecl) {
        self.found(&d.class, Some(d.ident.sym.to_string()));
        d.class.visit_children_with(self);
    }
    fn visit_class_expr(&mut self, e: &ClassExpr) {
        self.found(&e.class, None);
        e.class.visit_children_with(self);
    }
}

/// Whether the class says `implements Struct` (by name, as `f64` is read).
pub(super) fn implements_struct(c: &Class) -> bool {
    c.implements.iter().any(|i| matches!(&*i.expr, Expr::Ident(id) if id.sym == "Struct") && i.type_args.is_none())
}

/// The instance fields of a class as written: each one's name (none for a key that is not a plain
/// name) and its declared kind.
pub(super) fn written_fields(c: &Class) -> Vec<(Option<String>, Ty, Span)> {
    c.body
        .iter()
        .filter_map(|m| match m {
            ClassMember::ClassProp(p) if !p.is_static && !p.declare && !p.is_abstract => {
                let name = match &p.key {
                    PropName::Ident(id) => Some(id.sym.to_string()),
                    _ => None,
                };
                Some((name, ann_ty(p.type_ann.as_deref()), p.span))
            }
            _ => None,
        })
        .collect()
}

/// The field a helper's body reads of its parameter `p`: `p.x ?? e` or `p.x`.
pub(super) fn helper_field(body: &Expr, p: &str) -> Option<String> {
    let read = match unparen(body) {
        Expr::Bin(b) if b.op == BinaryOp::NullishCoalescing => unparen(&b.left),
        e => e,
    };
    match read {
        Expr::Member(m) if matches!(unparen(&m.obj), Expr::Ident(id) if id.sym == p) => match &m.prop {
            MemberProp::Ident(f) => Some(f.sym.to_string()),
            _ => None,
        },
        _ => None,
    }
}

/// The helper a function is: one plain parameter, its body one read of it.
pub(super) fn helper_of(params: &[Pat], body: Option<&Expr>) -> Option<String> {
    let ([Pat::Ident(p)], Some(body)) = (params, body) else { return None };
    helper_field(body, p.id.sym.as_str())
}

/// The hints a module's own annotations give (a script: a bundler's tree has none left), read by
/// name as `f64` is: each binding and result declared with a type that is a hint's, through the
/// module's type aliases, interfaces and unions.
pub(super) struct Annotations<'s> {
    /// The struct classes by name (their places), and every other class by name.
    structs: HashMap<String, BytePos>,
    classes: HashMap<String, BytePos>,
    aliases: HashMap<String, TsType>,
    interfaces: HashMap<String, Vec<(String, TsType)>>,
    /// The classes with fields declared with hints (a type naming one is a `Class` hint).
    hinted_classes: &'s HashSet<BytePos>,
    bindings: Vec<(BytePos, Hint)>,
    results: Vec<(BytePos, Hint)>,
}

impl Annotations<'_> {
    /// The hint `t` is (see `table::Hint`).
    fn hint(&self, t: &TsType, depth: usize) -> Option<Hint> {
        if depth > 8 {
            return None;
        }
        match t {
            TsType::TsTypeRef(r) => {
                let TsEntityName::Ident(id) = &r.type_name else { return None };
                let name = id.sym.as_str();
                if let Some(params) = &r.type_params {
                    return match (name, &params.params[..]) {
                        ("Array" | "ReadonlyArray", [e]) => self.array(e, depth + 1),
                        _ => None,
                    };
                }
                if let Some(p) = self.structs.get(name) {
                    return Some(Hint::Struct(*p));
                }
                if let Some(p) = self.classes.get(name).filter(|p| self.hinted_classes.contains(p)) {
                    return Some(Hint::Class(*p));
                }
                if let Some(a) = self.aliases.get(name) {
                    return self.hint(a, depth + 1);
                }
                if let Some(fields) = self.interfaces.get(name) {
                    return self.object(fields, depth + 1);
                }
                TypedArray::of_name(name).map(Hint::TypedArray)
            }
            TsType::TsArrayType(a) => self.array(&a.elem_type, depth + 1),
            TsType::TsTupleType(_) => Some(Hint::Array),
            TsType::TsKeywordType(k) if k.kind == TsKeywordTypeKind::TsStringKeyword => Some(Hint::String),
            TsType::TsTypeOperator(o) if o.op == TsTypeOperatorOp::ReadOnly => self.hint(&o.type_ann, depth + 1),
            TsType::TsParenthesizedType(p) => self.hint(&p.type_ann, depth + 1),
            TsType::TsTypeLit(l) => {
                let fields: Vec<(String, TsType)> = l.members.iter().filter_map(prop_signature).collect();
                self.object(&fields, depth + 1)
            }
            TsType::TsUnionOrIntersectionType(TsUnionOrIntersectionType::TsUnionType(u)) => {
                let hints: Vec<Hint> = u.types.iter().filter_map(|m| self.hint(m, depth + 1)).collect();
                union_hint(hints)
            }
            _ => None,
        }
    }

    /// The hint of an array whose elements are `e`: `f64` / `i32` (a dense array), a struct
    /// class (its instances), or anything else (an array: its `length`).
    fn array(&self, e: &TsType, depth: usize) -> Option<Hint> {
        match self.num(e, depth) {
            Some(k) => Some(Hint::DenseArray(k)),
            None => match self.hint(e, depth) {
                Some(Hint::Struct(p)) => Some(Hint::StructArray(p)),
                _ => Some(Hint::Array),
            },
        }
    }

    /// `f64` / `i32`, by name or through an alias.
    fn num(&self, t: &TsType, depth: usize) -> Option<NumType> {
        if depth > 8 {
            return None;
        }
        let TsType::TsTypeRef(r) = t else { return None };
        let TsEntityName::Ident(id) = &r.type_name else { return None };
        match id.sym.as_str() {
            "f64" => Some(NumType::F64),
            "i32" => Some(NumType::I32),
            n => self.num(self.aliases.get(n)?, depth + 1),
        }
    }

    fn object(&self, fields: &[(String, TsType)], depth: usize) -> Option<Hint> {
        let fields: Vec<(String, Hint)> = fields.iter().filter_map(|(n, t)| Some((n.clone(), self.field_hint(t, depth)?))).collect();
        (!fields.is_empty()).then_some(Hint::Object(fields))
    }

    /// The hint of a property or a field declared `t`: a number (`Hint::Number`), else `hint`.
    fn field_hint(&self, t: &TsType, depth: usize) -> Option<Hint> {
        if self.number(t, depth) { Some(Hint::Number) } else { self.hint(t, depth) }
    }

    /// Whether `t` is a number and nothing else: `number`, `f64` / `i32`, an alias of one, or a
    /// union of numbers with `undefined` / `null` (an optional property: read in arithmetic,
    /// `undefined` is NaN converted or not).
    fn number(&self, t: &TsType, depth: usize) -> bool {
        if depth > 8 {
            return false;
        }
        match t {
            TsType::TsKeywordType(k) => k.kind == TsKeywordTypeKind::TsNumberKeyword,
            TsType::TsParenthesizedType(p) => self.number(&p.type_ann, depth + 1),
            TsType::TsTypeRef(r) if r.type_params.is_none() => match &r.type_name {
                TsEntityName::Ident(id) => matches!(id.sym.as_str(), "f64" | "i32") || self.aliases.get(id.sym.as_str()).is_some_and(|a| self.number(a, depth + 1)),
                _ => false,
            },
            TsType::TsUnionOrIntersectionType(TsUnionOrIntersectionType::TsUnionType(u)) => {
                let nil = |m: &TsType| matches!(m, TsType::TsKeywordType(k) if matches!(k.kind, TsKeywordTypeKind::TsUndefinedKeyword | TsKeywordTypeKind::TsNullKeyword));
                u.types.iter().any(|m| self.number(m, depth + 1)) && u.types.iter().all(|m| nil(m) || self.number(m, depth + 1))
            }
            _ => false,
        }
    }
}

/// What a union predicts: its one member that is an instance (a struct's, a class's, an object
/// type's), else its one member of any other hint (`Vec3Like = Vec3 | readonly [number, number,
/// number] | number[]` is a `Vec3`).
pub(in crate::compile) fn union_hint(hints: Vec<Hint>) -> Option<Hint> {
    let (inst, other): (Vec<Hint>, Vec<Hint>) = hints.into_iter().partition(|h| matches!(h, Hint::Struct(_) | Hint::Class(_) | Hint::Object(_)));
    // An object type that says only which properties are numbers (`{ x: number; m: number }`)
    // yields to a class beside it: `P | { x: number; m: number }` is a `P`, as it was before
    // numbers were hints.
    let (plain, inst): (Vec<Hint>, Vec<Hint>) = inst.into_iter().partition(|h| matches!(h, Hint::Object(ps) if ps.iter().all(|(_, h)| *h == Hint::Number)));
    let one = |mut v: Vec<Hint>| {
        v.dedup();
        (v.len() == 1).then(|| v.pop().unwrap())
    };
    if !inst.is_empty() {
        one(inst)
    } else if !plain.is_empty() {
        one(plain)
    } else {
        one(other)
    }
}

/// A property signature of an object type or an interface with a plain name and a type.
pub(super) fn prop_signature(m: &TsTypeElement) -> Option<(String, TsType)> {
    let TsTypeElement::TsPropertySignature(p) = m else { return None };
    let Expr::Ident(id) = &*p.key else { return None };
    Some((id.sym.to_string(), (*p.type_ann.as_ref()?.type_ann).clone()))
}

impl Visit for Annotations<'_> {
    fn visit_binding_ident(&mut self, b: &BindingIdent) {
        if let Some(t) = &b.type_ann
            && let Some(h) = self.field_hint(&t.type_ann, 0)
        {
            self.bindings.push((b.id.span.lo, h));
        }
    }
    fn visit_function(&mut self, f: &Function) {
        if let Some(t) = &f.return_type
            && let Some(h) = self.field_hint(&t.type_ann, 0)
        {
            self.results.push((f.span.lo, h));
        }
        f.visit_children_with(self);
    }
    fn visit_arrow_expr(&mut self, a: &ArrowExpr) {
        if let Some(t) = &a.return_type
            && let Some(h) = self.field_hint(&t.type_ann, 0)
        {
            self.results.push((a.span.lo, h));
        }
        a.visit_children_with(self);
    }
}

/// The type aliases and the interfaces a module declares, by name.
pub(super) struct Aliases(HashMap<String, TsType>, HashMap<String, Vec<(String, TsType)>>);

impl Visit for Aliases {
    fn visit_ts_type_alias_decl(&mut self, d: &TsTypeAliasDecl) {
        if d.type_params.is_none() {
            self.0.insert(d.id.sym.to_string(), (*d.type_ann).clone());
        }
    }
    fn visit_ts_interface_decl(&mut self, d: &TsInterfaceDecl) {
        if d.type_params.is_none() && d.extends.is_empty() {
            self.1.insert(d.id.sym.to_string(), d.body.body.iter().filter_map(prop_signature).collect());
        }
    }
}

/// The `a.length = n` that make holes where the module shows it (see `check_dense_write`): `a` a
/// variable declared `f64[]` / `i32[]`, once in the module, with a literal of fewer elements than
/// the literal `n` (an array literal, `new Array(k)`), and used nowhere but in element and
/// `length` reads and in those assignments, so nothing else changes its length.
pub(super) fn short_lengths(stmts: &[Stmt], bindings: &HashMap<BytePos, Pred>) -> HashSet<BytePos> {
    struct Made<'b>(&'b HashMap<BytePos, Pred>, HashMap<String, Option<usize>>);
    impl Visit for Made<'_> {
        fn visit_var_declarator(&mut self, d: &VarDeclarator) {
            if let Pat::Ident(id) = &d.name
                && matches!(self.0.get(&id.id.span.lo), Some(Pred::Dense(..)))
            {
                let len = d.init.as_deref().and_then(|e| match unparen(e) {
                    Expr::Array(a) if a.elems.iter().all(|e| e.as_ref().is_some_and(|e| e.spread.is_none())) => Some(a.elems.len()),
                    Expr::New(n) if matches!(unparen(&n.callee), Expr::Ident(c) if c.sym == "Array") => match n.args.as_deref() {
                        Some([a]) if a.spread.is_none() => const_num(&a.expr).filter(|k| *k >= 0.0 && k.fract() == 0.0).map(|k| k as usize),
                        _ => None,
                    },
                    _ => None,
                });
                // Declared twice: no answer for the name.
                let e = self.1.entry(id.id.sym.to_string()).or_insert(len);
                if *e != len {
                    *e = None;
                }
            }
            d.visit_children_with(self);
        }
    }
    struct Uses<'n> {
        name: &'n str,
        other: bool,
        lengths: Vec<(BytePos, f64)>,
    }
    impl Visit for Uses<'_> {
        fn visit_assign_expr(&mut self, a: &AssignExpr) {
            if let AssignTarget::Simple(SimpleAssignTarget::Member(m)) = &a.left
                && matches!(unparen(&m.obj), Expr::Ident(id) if id.sym == self.name)
            {
                match (&m.prop, const_num(&a.right)) {
                    (MemberProp::Ident(f), Some(n)) if f.sym == "length" && a.op == AssignOp::Assign => self.lengths.push((m.span.lo, n)),
                    _ => self.other = true,
                }
                a.right.visit_with(self);
                return;
            }
            a.visit_children_with(self);
        }
        fn visit_member_expr(&mut self, m: &MemberExpr) {
            if matches!(unparen(&m.obj), Expr::Ident(id) if id.sym == self.name) {
                m.prop.visit_with(self);
                return;
            }
            m.visit_children_with(self);
        }
        fn visit_call_expr(&mut self, c: &CallExpr) {
            if let Callee::Expr(f) = &c.callee
                && let Expr::Member(m) = unparen(f)
                && matches!(unparen(&m.obj), Expr::Ident(id) if id.sym == self.name)
            {
                self.other = true;
            }
            c.visit_children_with(self);
        }
        fn visit_update_expr(&mut self, u: &UpdateExpr) {
            if let Expr::Member(m) = unparen(&u.arg)
                && matches!(unparen(&m.obj), Expr::Ident(id) if id.sym == self.name)
            {
                self.other = true;
            }
            u.visit_children_with(self);
        }
        fn visit_binding_ident(&mut self, _: &BindingIdent) {}
        fn visit_ident(&mut self, id: &Ident) {
            if id.sym == self.name {
                self.other = true;
            }
        }
    }
    let mut out = HashSet::new();
    if !bindings.values().any(|p| matches!(p, Pred::Dense(..))) {
        return out;
    }
    let mut made = Made(bindings, HashMap::new());
    stmts.visit_with(&mut made);
    for (name, len) in made.1 {
        let Some(len) = len else { continue };
        let mut u = Uses { name: &name, other: false, lengths: Vec::new() };
        stmts.visit_with(&mut u);
        if !u.other {
            out.extend(u.lengths.into_iter().filter(|(_, n)| *n > len as f64).map(|(at, _)| at));
        }
    }
    out
}

/// `x.length` of the variable `name`.
pub(super) fn is_length_of(e: &Expr, name: &str) -> bool {
    matches!(unparen(e), Expr::Member(m) if matches!(unparen(&m.obj), Expr::Ident(id) if id.sym == name) && matches!(&m.prop, MemberProp::Ident(f) if f.sym == "length"))
}

/// An element of a literal that can be a number: anything but a literal that is not one.
pub(super) fn number_like(e: &Expr) -> bool {
    match unparen(e) {
        Expr::Lit(Lit::Num(_)) => true,
        Expr::Lit(_) | Expr::Array(_) | Expr::Object(_) | Expr::Tpl(_) | Expr::Fn(_) | Expr::Arrow(_) | Expr::Class(_) => false,
        Expr::Unary(u) if u.op == UnaryOp::Minus || u.op == UnaryOp::Plus => number_like(&u.arg) || !matches!(unparen(&u.arg), Expr::Lit(_)),
        Expr::Ident(id) => id.sym != "undefined",
        _ => true,
    }
}

/// Whether a module statement runs no code of the program, so that nothing it does can call a
/// function: a function declaration, a class whose definition evaluates nothing (no computed key,
/// no static initializer but an inert one, no static block, a heritage that is a name), a
/// declaration whose initializers are `inert_expr`s, an empty statement.
pub(super) fn inert(s: &Stmt) -> bool {
    match s {
        Stmt::Empty(_) => true,
        Stmt::Decl(Decl::Fn(_)) => true,
        Stmt::Decl(Decl::Class(c)) => inert_class(&c.class),
        Stmt::Decl(Decl::Var(v)) => v.decls.iter().all(|d| matches!(d.name, Pat::Ident(_)) && d.init.as_deref().is_none_or(inert_expr)),
        _ => false,
    }
}

pub(super) fn inert_class(c: &Class) -> bool {
    c.decorators.is_empty()
        && c.super_class.as_deref().is_none_or(|e| matches!(unparen(e), Expr::Ident(_)))
        && c.body.iter().all(|m| match m {
            ClassMember::Constructor(_) | ClassMember::Empty(_) | ClassMember::TsIndexSignature(_) => true,
            ClassMember::Method(m) => !matches!(m.key, PropName::Computed(_)),
            ClassMember::PrivateMethod(_) => true,
            ClassMember::ClassProp(p) => !matches!(p.key, PropName::Computed(_)) && (!p.is_static || p.value.as_deref().is_none_or(inert_expr)),
            ClassMember::PrivateProp(p) => !p.is_static || p.value.as_deref().is_none_or(inert_expr),
            _ => false,
        })
}

/// An expression whose evaluation runs no code of the program: a literal, a function or a class
/// made (`inert_class`), a name read, a number with a sign, an array or object literal of such
/// (no spread, no computed key: a method or an accessor defined runs nothing). A property read or
/// an operator on anything but literals could run a getter or a `valueOf`.
pub(super) fn inert_expr(e: &Expr) -> bool {
    match unparen(e) {
        Expr::Lit(_) | Expr::Fn(_) | Expr::Arrow(_) | Expr::Ident(_) => true,
        Expr::Tpl(t) => t.exprs.is_empty(),
        Expr::Class(c) => inert_class(&c.class),
        // `+1n` throws.
        Expr::Unary(u) => {
            matches!(u.op, UnaryOp::Minus | UnaryOp::Plus | UnaryOp::Bang)
                && matches!(unparen(&u.arg), Expr::Lit(l) if u.op != UnaryOp::Plus || !matches!(l, Lit::BigInt(_)))
        }
        Expr::Array(a) => a.elems.iter().all(|x| x.as_ref().is_none_or(|x| x.spread.is_none() && inert_expr(&x.expr))),
        Expr::Object(o) => o.props.iter().all(|p| match p {
            PropOrSpread::Spread(_) => false,
            PropOrSpread::Prop(p) => match &**p {
                Prop::Shorthand(_) => true,
                Prop::KeyValue(kv) => !matches!(kv.key, PropName::Computed(_)) && inert_expr(&kv.value),
                Prop::Method(m) => !matches!(m.key, PropName::Computed(_)),
                Prop::Getter(g) => !matches!(g.key, PropName::Computed(_)),
                Prop::Setter(s) => !matches!(s.key, PropName::Computed(_)),
                Prop::Assign(_) => false,
            },
        }),
        _ => false,
    }
}

/// The module-level helpers (see `Helper`) whose binding the module never assigns.
pub(super) fn helpers(stmts: &[Stmt]) -> HashMap<String, Helper> {
    // The statements from the first, each of which runs no code.
    let inert_prefix = stmts.iter().take_while(|s| inert(s)).count();
    let mut out = HashMap::new();
    for (index, s) in stmts.iter().enumerate() {
        match s {
            Stmt::Decl(Decl::Var(v)) if v.kind != VarDeclKind::Var => {
                for d in &v.decls {
                    let (Pat::Ident(id), Some(init)) = (&d.name, &d.init) else { continue };
                    let field = match unparen(init) {
                        Expr::Arrow(a) if !a.is_async && !a.is_generator => match &*a.body {
                            ArrowFunctionBody::Expr(e) => helper_of(&a.params, Some(e)),
                            ArrowFunctionBody::FunctionBody(b) => helper_of(&a.params, returned(&b.stmts)),
                        },
                        Expr::Fn(f) if !f.function.is_async && !f.function.is_generator => {
                            let params: Vec<Pat> = f.function.params.iter().map(|p| p.pat.clone()).collect();
                            helper_of(&params, f.function.body.as_ref().and_then(|b| returned(&b.stmts)))
                        }
                        _ => None,
                    };
                    if let Some(field) = field {
                        out.insert(id.id.sym.to_string(), Helper { field, index, hoisted: false, early: index < inert_prefix });
                    }
                }
            }
            Stmt::Decl(Decl::Fn(f)) if !f.function.is_async && !f.function.is_generator => {
                let params: Vec<Pat> = f.function.params.iter().map(|p| p.pat.clone()).collect();
                if let Some(field) = helper_of(&params, f.function.body.as_ref().and_then(|b| returned(&b.stmts))) {
                    out.insert(f.ident.sym.to_string(), Helper { field, index, hoisted: true, early: true });
                }
            }
            _ => {}
        }
    }
    if !out.is_empty() {
        // Not a binding the module's code writes, where no scope between has one of that name
        // (a minifier gives a function's own locals the helpers' short names).
        let written = crate::compile::infer::module_writes(stmts);
        out.retain(|name, _| !written.contains(name));
    }
    out
}

/// The expression a body of one `return e` returns.
pub(super) fn returned(stmts: &[Stmt]) -> Option<&Expr> {
    match stmts {
        [Stmt::Return(ReturnStmt { arg: Some(e), .. })] => Some(e),
        _ => None,
    }
}

/// Whether the module makes a typed array by its class's name (`new Float32Array(n)`).
struct TypedNews(bool);

impl Visit for TypedNews {
    fn visit_new_expr(&mut self, n: &NewExpr) {
        if let Expr::Ident(id) = unparen(&n.callee) {
            self.0 |= TypedArray::of_name(id.sym.as_str()).is_some();
        }
        if !self.0 {
            n.visit_children_with(self);
        }
    }
}

impl Compiler {
    /// What the compile knows of the module's struct classes, its predictions and its helpers
    /// (`stmts`: the module's statements, as `module` compiles them).
    pub(in crate::compile) fn prepare_structs(&mut self, stmts: &[Stmt]) {
        let mut s = Structs::default();
        let mut classes = Classes(Vec::new());
        stmts.visit_with(&mut classes);
        let table = self.table.types().clone();
        let mut aliases = Aliases(HashMap::new(), HashMap::new());
        stmts.visit_with(&mut aliases);
        for c in &classes.0 {
            let pos = c.pos;
            if pos.is_dummy() || self.table.is_dropped(pos) {
                continue;
            }
            let fields: Vec<(String, Option<Ty>)> = match table.structs.get(&pos) {
                Some(f) => f.iter().map(|(n, t)| (n.clone(), t.map(|t| t.ty()))).collect(),
                None if c.implements => c.written.clone(),
                None => continue,
            };
            let id = s.list.len();
            s.list.push(StructInfo { pos, fields, refs: HashMap::new(), methods: c.methods.clone() });
            s.at.insert(pos, id);
            if let Some(n) = &c.name {
                s.names.insert(n.clone(), id);
            }
        }
        // The annotations of a script read by name (a bundler's tree has none left).
        let struct_names: HashMap<String, BytePos> = s.names.iter().map(|(n, id)| (n.clone(), s.list[*id].pos)).collect();
        let class_names: HashMap<String, BytePos> = classes.0.iter().filter_map(|c| Some((c.name.clone()?, c.pos))).collect();
        let empty = HashSet::new();
        let read = Annotations {
            structs: struct_names,
            classes: class_names,
            aliases: aliases.0,
            interfaces: aliases.1,
            hinted_classes: &empty,
            bindings: Vec::new(),
            results: Vec::new(),
        };
        // Each class's fields declared with hints: the table's, else the annotations'.
        let mut class_hints: Vec<(BytePos, Vec<(String, Hint)>)> = Vec::new();
        for c in &classes.0 {
            if c.pos.is_dummy() || s.at.contains_key(&c.pos) {
                continue;
            }
            let hints: Vec<(String, Hint)> = match table.field_hints.get(&c.pos) {
                Some(f) => f.clone(),
                None => c.typed.iter().filter_map(|(n, t)| Some((n.clone(), read.field_hint(t, 0)?))).collect(),
            };
            if !hints.is_empty() {
                class_hints.push((c.pos, hints));
            }
        }
        // Their objects first (a field may name another such class), then the fields' predictions.
        for (pos, _) in &class_hints {
            let methods = classes.0.iter().find(|c| c.pos == *pos).map(|c| c.methods.clone()).unwrap_or_default();
            s.objs.push(ObjInfo { fields: Vec::new(), nums: HashSet::new(), methods });
            s.class_obj.insert(*pos, s.objs.len() - 1);
        }
        for (pos, hints) in &class_hints {
            let fields = hints.iter().map(|(n, h)| (n.clone(), s.pred_of_hint(h))).filter(|(_, p)| !matches!(p, Pred::None | Pred::Num)).collect();
            let i = s.class_obj[pos];
            s.objs[i].fields = fields;
            s.objs[i].nums = hints.iter().filter(|(_, h)| *h == Hint::Number).map(|(n, _)| n.clone()).collect();
            if self.table.mode == Mode::Lenient && table.field_hints.contains_key(pos) {
                s.hinted.insert(*pos);
            }
        }
        // A struct class's fields declared with a hint are references (a slot that holds any
        // value), each predicted what the hint says.
        for c in &classes.0 {
            let Some(&id) = s.at.get(&c.pos) else { continue };
            let hints: Vec<(String, Hint)> = match table.field_hints.get(&c.pos) {
                Some(f) => f.clone(),
                None => c.typed.iter().filter_map(|(n, t)| Some((n.clone(), read.hint(t, 0)?))).collect(),
            };
            for (name, h) in hints {
                // An array of anything and a string say only what a `length` is: no reference a
                // struct may hold (its fields are numbers and the references the rules name).
                if matches!(h, Hint::Array | Hint::String) {
                    continue;
                }
                let p = s.pred_of_hint(&h);
                let info = &mut s.list[id];
                if let Some(f) = info.fields.iter_mut().find(|(n, k)| *n == name && k.is_none()) {
                    f.1 = Some(Ty::Dyn);
                }
                if !matches!(p, Pred::None | Pred::Num) {
                    info.refs.insert(name, p);
                }
            }
            if self.table.mode == Mode::Lenient && table.field_hints.contains_key(&c.pos) {
                s.hinted.insert(c.pos);
            }
        }
        // The table's predictions, of the struct classes this compile has, and its hints.
        for (at, class) in &table.predictions {
            if let Some(id) = s.at.get(class) {
                s.bindings.insert(*at, Pred::Inst(*id));
            }
        }
        for (at, class) in &table.result_predictions {
            if let Some(id) = s.at.get(class) {
                s.results.insert(*at, Pred::Inst(*id));
            }
        }
        for (at, h) in &table.hints {
            let p = s.pred_of_hint(h);
            if p != Pred::None && !at.is_dummy() && !self.table.is_dropped(*at) {
                s.bindings.entry(*at).or_insert(p);
                s.from_hints.insert(*at);
            }
        }
        for (at, h) in &table.result_hints {
            let p = s.pred_of_hint(h);
            if p != Pred::None && !at.is_dummy() && !self.table.is_dropped(*at) {
                s.results.entry(*at).or_insert(p);
                s.from_hints.insert(*at);
            }
        }
        // The module's own annotations (a script; a bundler's tree has none left).
        let hinted_classes: HashSet<BytePos> = s.class_obj.keys().copied().collect();
        let mut a = Annotations { hinted_classes: &hinted_classes, ..read };
        stmts.visit_with(&mut a);
        let (bindings, results) = (core::mem::take(&mut a.bindings), core::mem::take(&mut a.results));
        for (at, h) in bindings {
            let p = s.pred_of_hint(&h);
            if p != Pred::None {
                s.bindings.insert(at, p);
            }
        }
        for (at, h) in results {
            let p = s.pred_of_hint(&h);
            if p != Pred::None {
                s.results.insert(at, p);
            }
        }
        if s.any() {
            s.helpers = helpers(stmts);
            // A parameter's declared type, by its annotation or the table (`table::binding_ty`).
            let param_ty = |id: &BindingIdent| match crate::compile::typed::ann_ty(id.type_ann.as_deref()) {
                Ty::Dyn => self.table_ty(id.id.span.lo),
                t => t,
            };
            s.dense_callees = crate::compile::fresh::dense_callees(stmts, &s, &param_ty);
        }
        // The methods' declared results: the table's, else the annotations'.
        for c in &classes.0 {
            for (at, t) in &c.results {
                s.method_results.insert(*at, *t);
            }
            for at in c.methods.values() {
                if !at.is_dummy()
                    && !self.table.is_dropped(*at)
                    && let Some(t) = table.results.get(at)
                {
                    s.method_results.insert(*at, t.ty());
                }
            }
        }
        if self.table.mode != Mode::Lenient {
            s.short_lengths = short_lengths(stmts, &s.bindings);
        }
        let mut news = TypedNews(false);
        stmts.visit_with(&mut news);
        s.typed_news = news.0;
        self.structs = s;
    }
}
