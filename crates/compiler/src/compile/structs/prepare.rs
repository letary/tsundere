//! What a compile knows before it compiles: the module's classes, the hints of its
//! annotations (a script's own: a bundler's tree brings a table) and of the table, the helpers.

use std::borrow::Cow;

use swc_ecma_visit::{VisitMut, VisitMutWith};

use super::*;

/// A class of the module, at any depth: what the predictions need of it.
pub(super) struct Found {
    pos: BytePos,
    /// Its declaration's name (a type name the annotations can use).
    name: Option<String>,
    /// The name its value has in the module, which an `extends` names it by: its declaration's, or
    /// the variable it initialises (`let B = class extends A {}`, as a bundler writes a class).
    bound: Option<String>,
    /// Its instance fields with a plain name and a type annotation (for their hints).
    typed: Vec<(String, TsType)>,
    methods: HashMap<String, BytePos>,
    /// Its instance getters, by name: where each one's function starts (its result's prediction).
    getters: HashMap<String, BytePos>,
    /// Its static methods declared to return `f64` / `i32`, by name: where each one's function
    /// starts (`Vec3.dot(a, b)`, a call on the class itself).
    statics: HashMap<String, BytePos>,
    /// Its methods' and getters' results declared `f64` / `i32`, by where each function starts.
    results: Vec<(BytePos, Ty)>,
    /// The class it extends, when that is a name.
    heritage: Option<String>,
    /// Its layout's names and whether every field is among them (`class::layout_names`).
    layout: Vec<String>,
    whole: bool,
    /// Its instance fields declared `f64` / `i32` that keep it (`typed_contracts`).
    contracts: Vec<(String, Ty)>,
    /// Its instance fields with a plain name, and whether each has an initialiser.
    values: Vec<(String, bool)>,
    /// The names its prototype has (methods and accessors), which no layout gives an instance.
    members: Vec<String>,
}

/// The classes of a module, and the type parameters in scope where the visit is.
pub(super) struct Classes(Vec<Found>, TypeScope);

impl Classes {
    /// A class as the compile sees it.
    fn found(&mut self, c: &Class, name: Option<String>, bound: Option<String>) {
        // A field declared with a type parameter (its class's, or an enclosing function's) is
        // anything: an ordinary slot, with no hint.
        let params: Vec<String> = self.1.0.iter().cloned().chain(param_names(c.type_params.as_deref())).collect();
        let (layout, whole) = crate::compile::class::layout_names(c);
        let contracts = typed_contracts(c, whole);
        let values = c
            .body
            .iter()
            .filter_map(|m| match m {
                ClassMember::ClassProp(p) if !p.is_static && !p.declare && !p.is_abstract => match &p.key {
                    PropName::Ident(id) => Some((id.sym.to_string(), p.value.is_some())),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        let heritage = c.super_class.as_deref().and_then(|h| match unparen(h) {
            Expr::Ident(id) => Some(id.sym.to_string()),
            _ => None,
        });
        let members = c
            .body
            .iter()
            .filter_map(|m| match m {
                ClassMember::Method(m) if !m.is_static => match &m.key {
                    PropName::Ident(id) => Some(id.sym.to_string()),
                    PropName::Str(s) => s.value.as_str().map(String::from),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        let typed = c
            .body
            .iter()
            .filter_map(|m| match m {
                ClassMember::ClassProp(p) if !p.is_static && !p.is_abstract => match (&p.key, &p.type_ann) {
                    (PropName::Ident(id), Some(t)) => Some((id.sym.to_string(), erase(&t.type_ann, &params).into_owned())),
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
        let getters = c
            .body
            .iter()
            .filter_map(|m| match m {
                ClassMember::Method(m) if !m.is_static && m.kind == MethodKind::Getter => match &m.key {
                    PropName::Ident(id) => Some((id.sym.to_string(), m.function.span.lo)),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        let statics = c
            .body
            .iter()
            .filter_map(|m| match m {
                ClassMember::Method(m) if m.is_static && m.kind == MethodKind::Method && ann_ty(m.function.return_type.as_deref()) != Ty::Dyn => match &m.key {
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
                // A static method's: a call on the class itself reads it (`statics`).
                ClassMember::Method(m) if m.is_static && m.kind == MethodKind::Method => Some((m.function.span.lo, ann_ty(m.function.return_type.as_deref()))),
                // A getter's too: a read of it is what a call of it gives (`convert::num_prop`).
                ClassMember::Method(m) if !m.is_static && matches!(m.kind, MethodKind::Method | MethodKind::Getter) => Some((m.function.span.lo, ann_ty(m.function.return_type.as_deref()))),
                _ => None,
            })
            .filter(|(_, t)| *t != Ty::Dyn)
            .collect();
        self.0.push(Found {
            pos: c.span.lo,
            name,
            bound,
            typed,
            methods,
            getters,
            statics,
            results,
            heritage,
            layout,
            whole,
            contracts,
            values,
            members,
        });
    }
}

/// `typed_contracts` of a class a bundler's table gives the fields' types of (`TypeTable::
/// field_types`): those of its fields the tree defines with an initialiser, in a layout of plain
/// names.
fn table_contracts(values: &[(String, bool)], whole: bool, types: &[(String, NumType)]) -> Vec<(String, Ty)> {
    if !whole {
        return Vec::new();
    }
    types.iter().filter(|(n, _)| n != "__proto__" && values.iter().any(|(m, v)| m == n && *v)).map(|(n, t)| (n.clone(), t.ty())).collect()
}

/// The instance fields of an ordinary class declared `f64` / `i32` that keep that contract
/// (docs/language.md, "Typed fields"): under a plain name, with an initialiser, not optional, in a
/// layout of plain names (`whole`: a field under a computed name is defined after the instance
/// is made, which leaves its typed layout). A strict compile reports the others
/// (`rules::typed_field_rules`).
pub(super) fn typed_contracts(c: &Class, whole: bool) -> Vec<(String, Ty)> {
    if !whole {
        return Vec::new();
    }
    c.body
        .iter()
        .filter_map(|m| match m {
            ClassMember::ClassProp(p) if !p.is_static && !p.declare && !p.is_abstract && !p.is_optional && p.value.is_some() => {
                let PropName::Ident(id) = &p.key else { return None };
                let t = ann_ty(p.type_ann.as_deref());
                (t != Ty::Dyn && id.sym != "__proto__").then(|| (id.sym.to_string(), t))
            }
            _ => None,
        })
        .collect()
}

/// The names `Object.prototype` has, which no class's layout gives an instance (nor `__proto__`).
const OBJECT_NAMES: &[&str] = &[
    "__proto__", "constructor", "toString", "toLocaleString", "valueOf", "hasOwnProperty", "isPrototypeOf", "propertyIsEnumerable",
    "__defineGetter__", "__defineSetter__", "__lookupGetter__", "__lookupSetter__",
];

/// What the compile guesses of a class's instances (`func::layout_shape` makes them): its layout,
/// those of the classes of its chain the module declares by name (`by_name`) first, each name with
/// the kind the furthest class gives it. A name up the prototype chain (a method's,
/// `Object.prototype`'s) is left out, as it is at run time. Where the chain
/// leaves the module the guess is the classes the module has.
fn chain_of(classes: &[Found], at: usize, by_name: &Bases) -> Vec<(String, Ty)> {
    let chain = chain(classes, at, by_name);
    let mut layout: Vec<(String, Ty)> = Vec::new();
    for &k in chain.iter().rev() {
        let f = &classes[k];
        for n in &f.layout {
            if !layout.iter().any(|(m, _)| m == n) {
                let t = f.contracts.iter().find(|(m, _)| m == n).map_or(Ty::Dyn, |(_, t)| *t);
                layout.push((n.clone(), t));
            }
        }
    }
    let taken = |n: &str| OBJECT_NAMES.contains(&n) || chain.iter().any(|&k| classes[k].members.iter().any(|m| m == n));
    layout.retain(|(m, _)| !taken(m));
    layout
}

/// The classes an `extends` may name, by their index.
struct Bases<'a> {
    /// The module's own (a statement of its top level), with where each one's node starts: the
    /// `extends` of one of them names another whatever an inner scope calls so (a minifier gives a
    /// name again in every scope that does not see it).
    top: HashMap<&'a str, usize>,
    top_at: HashSet<BytePos>,
    /// Those of any depth whose name nothing else of the module has.
    once: HashMap<&'a str, usize>,
}

impl Bases<'_> {
    /// The class `name` is in the `extends` of the class at `pos`.
    fn of(&self, pos: BytePos, name: &str) -> Option<usize> {
        let by = if self.top_at.contains(&pos) { &self.top } else { &self.once };
        by.get(name).copied()
    }
}

/// The classes the module's own statements declare or store in a variable, by where each starts.
fn top_classes(stmts: &[Stmt]) -> HashSet<BytePos> {
    let mut out = HashSet::new();
    for s in stmts {
        match s {
            Stmt::Decl(Decl::Class(d)) => _ = out.insert(d.class.span.lo),
            Stmt::Decl(Decl::Var(v)) if v.kind != VarDeclKind::Var => {
                out.extend(v.decls.iter().filter_map(|d| match d.init.as_deref().map(unparen) {
                    Some(Expr::Class(e)) if matches!(d.name, Pat::Ident(_)) => Some(e.class.span.lo),
                    _ => None,
                }));
            }
            _ => {}
        }
    }
    out
}

/// The class at `at` and the classes it extends that the module declares by name (`by_name`), the
/// nearest first.
fn chain(classes: &[Found], at: usize, by_name: &Bases) -> Vec<usize> {
    let mut chain = vec![at];
    while chain.len() < 32 {
        let Some(up) = classes[*chain.last().unwrap()].heritage.as_deref().and_then(|h| by_name.of(classes[*chain.last().unwrap()].pos, h)) else { break };
        if chain.contains(&up) {
            break;
        }
        chain.push(up);
    }
    chain
}

/// What the compile predicts of a class's instances (`prepare_structs`): its fields' hints, its
/// typed fields and its whole layout with the slots the compile guesses, its methods and getters
/// (theirs and those of the classes it extends that the module declares).
struct ClassHints {
    pos: BytePos,
    hints: Vec<(String, Hint)>,
    typed: Vec<(String, usize, Ty)>,
    layout: Vec<(String, usize, Ty)>,
    methods: HashMap<String, BytePos>,
    getters: HashMap<String, BytePos>,
    statics: HashMap<String, BytePos>,
}

/// How many times the module declares each name (a binding, a function, a class, at any depth).
struct Declared(HashMap<String, usize>);

impl Declared {
    fn note(&mut self, name: &str) {
        *self.0.entry(name.to_string()).or_default() += 1;
    }
}

impl Visit for Declared {
    fn visit_binding_ident(&mut self, b: &BindingIdent) {
        self.note(b.id.sym.as_str());
    }
    fn visit_fn_decl(&mut self, d: &FnDecl) {
        self.note(d.ident.sym.as_str());
        d.visit_children_with(self);
    }
    fn visit_class_decl(&mut self, d: &ClassDecl) {
        self.note(d.ident.sym.as_str());
        d.visit_children_with(self);
    }
    fn visit_fn_expr(&mut self, f: &FnExpr) {
        if let Some(id) = &f.ident {
            self.note(id.sym.as_str());
        }
        f.visit_children_with(self);
    }
    fn visit_class_expr(&mut self, c: &ClassExpr) {
        if let Some(id) = &c.ident {
            self.note(id.sym.as_str());
        }
        c.visit_children_with(self);
    }
}

impl Visit for Classes {
    fn visit_class_decl(&mut self, d: &ClassDecl) {
        let name = Some(d.ident.sym.to_string());
        self.found(&d.class, name.clone(), name);
        d.class.visit_with(self);
    }
    fn visit_class_expr(&mut self, e: &ClassExpr) {
        self.found(&e.class, None, None);
        e.class.visit_with(self);
    }
    fn visit_var_declarator(&mut self, d: &VarDeclarator) {
        match (&d.name, d.init.as_deref().map(unparen)) {
            (Pat::Ident(b), Some(Expr::Class(e))) => {
                self.found(&e.class, None, Some(b.id.sym.to_string()));
                e.class.visit_with(self);
            }
            _ => d.visit_children_with(self),
        }
    }
    fn visit_class(&mut self, c: &Class) {
        let n = self.1.enter(c.type_params.as_deref());
        c.visit_children_with(self);
        self.1.0.truncate(n);
    }
    fn visit_function(&mut self, f: &Function) {
        let n = self.1.enter(f.type_params.as_deref());
        f.visit_children_with(self);
        self.1.0.truncate(n);
    }
    fn visit_arrow_expr(&mut self, a: &ArrowExpr) {
        let n = self.1.enter(a.type_params.as_deref());
        a.visit_children_with(self);
        self.1.0.truncate(n);
    }
}

/// The type parameters in scope where a visit of the module is: those of the classes, functions
/// and arrows around it. Such a name is no type of the module (`erase`).
#[derive(Default)]
pub(super) struct TypeScope(Vec<String>);

impl TypeScope {
    /// Adds the parameters `d` declares; what to truncate to when its scope ends.
    fn enter(&mut self, d: Option<&TsTypeParamDecl>) -> usize {
        let n = self.0.len();
        self.0.extend(param_names(d));
        n
    }
}

/// The names of the type parameters `d` declares (`class Ev<T, H>`: `T` and `H`).
fn param_names(d: Option<&TsTypeParamDecl>) -> impl Iterator<Item = String> + '_ {
    d.into_iter().flat_map(|d| &d.params).map(|p| p.name.sym.to_string())
}

/// `t` with the type parameters `names` taken for anything (`any`): a parameter is never the
/// type of the module that has its name (`class T {}` beside `type Itself<T> = T`), and says
/// nothing of a value whatever its argument is.
pub(super) fn erase<'t>(t: &'t TsType, names: &[String]) -> Cow<'t, TsType> {
    struct Erase<'n>(&'n [String]);
    impl VisitMut for Erase<'_> {
        fn visit_mut_ts_type(&mut self, t: &mut TsType) {
            let param = match t {
                TsType::TsTypeRef(r) => matches!(&r.type_name, TsEntityName::Ident(id) if self.0.iter().any(|n| id.sym.as_str() == n)).then_some(r.span),
                _ => None,
            };
            match param {
                Some(span) => *t = TsType::TsKeywordType(TsKeywordType { span, kind: TsKeywordTypeKind::TsAnyKeyword }),
                None => t.visit_mut_children_with(self),
            }
        }
    }
    if names.is_empty() {
        return Cow::Borrowed(t);
    }
    let mut t = t.clone();
    t.visit_mut_with(&mut Erase(names));
    Cow::Owned(t)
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
pub(super) struct Annotations {
    /// The classes by name.
    classes: HashMap<String, BytePos>,
    types: TypeNames,
    /// The classes with fields declared with hints (a type naming one is a `Class` hint).
    hinted_classes: HashSet<BytePos>,
    bindings: Vec<(BytePos, Hint)>,
    results: Vec<(BytePos, Hint)>,
    /// The results declared with an object type, as written, by where their functions start:
    /// what the rules of a literal one returns read (`object_rules`).
    result_types: Vec<(BytePos, TsType)>,
    /// The type parameters in scope where the visit is.
    scope: TypeScope,
}

/// A property of an object type or an interface with a plain name and a type: its name, its type,
/// and whether it is optional (`x?: T`).
#[derive(Clone)]
pub(super) struct Member {
    pub(super) name: String,
    pub(super) ty: TsType,
    pub(super) optional: bool,
}

/// The type aliases and the interfaces a module declares, by name (a module as written: a
/// bundler's tree has none left).
#[derive(Default)]
pub(super) struct TypeNames {
    aliases: HashMap<String, TsType>,
    interfaces: HashMap<String, Vec<Member>>,
}

impl TypeNames {
    /// `f64` / `i32`, by name or through an alias.
    pub(super) fn num(&self, t: &TsType, depth: usize) -> Option<NumType> {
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

    /// The element type of the array type `t` (`T[]`, `Array<T>`, `ReadonlyArray<T>`, through the
    /// aliases, parentheses and `readonly`), as `Annotations::hint` reads an array's hint.
    pub(super) fn element(&self, t: &TsType, depth: usize) -> Option<TsType> {
        if depth > 8 {
            return None;
        }
        match t {
            TsType::TsArrayType(a) => Some((*a.elem_type).clone()),
            TsType::TsTypeRef(r) => {
                let TsEntityName::Ident(id) = &r.type_name else { return None };
                let name = id.sym.as_str();
                match (name, r.type_params.as_deref().map(|p| &p.params[..])) {
                    ("Array" | "ReadonlyArray", Some([e])) => Some((**e).clone()),
                    _ => self.aliases.get(name).and_then(|a| self.element(a, depth + 1)),
                }
            }
            TsType::TsParenthesizedType(p) => self.element(&p.type_ann, depth + 1),
            TsType::TsTypeOperator(o) if o.op == TsTypeOperatorOp::ReadOnly => self.element(&o.type_ann, depth + 1),
            _ => None,
        }
    }

    /// The properties of the object type `t` (an object type literal or an interface, through the
    /// aliases, parentheses, `readonly` and a union's one member that is an object type), as
    /// `Annotations::hint` reads an object's hint.
    pub(super) fn members(&self, t: &TsType, depth: usize) -> Option<Vec<Member>> {
        if depth > 8 {
            return None;
        }
        match t {
            TsType::TsTypeLit(l) => Some(l.members.iter().filter_map(prop_signature).collect()),
            // (An alias with type parameters is the same for any arguments: `Aliases`.)
            TsType::TsTypeRef(r) => {
                let TsEntityName::Ident(id) = &r.type_name else { return None };
                let name = id.sym.as_str();
                match self.aliases.get(name) {
                    Some(a) => self.members(a, depth + 1),
                    None if r.type_params.is_none() => self.interfaces.get(name).cloned(),
                    None => None,
                }
            }
            TsType::TsParenthesizedType(p) => self.members(&p.type_ann, depth + 1),
            TsType::TsTypeOperator(o) if o.op == TsTypeOperatorOp::ReadOnly => self.members(&o.type_ann, depth + 1),
            TsType::TsUnionOrIntersectionType(TsUnionOrIntersectionType::TsUnionType(u)) => {
                let mut objects = u.types.iter().filter_map(|m| self.members(m, depth + 1));
                let one = objects.next()?;
                objects.next().is_none().then_some(one)
            }
            _ => None,
        }
    }
}

impl Annotations {
    /// The hint `t` is (see `table::Hint`).
    fn hint(&self, t: &TsType, depth: usize) -> Option<Hint> {
        if depth > 8 {
            return None;
        }
        match t {
            TsType::TsTypeRef(r) => {
                let TsEntityName::Ident(id) = &r.type_name else { return None };
                let name = id.sym.as_str();
                let args = r.type_params.as_deref().map(|p| &p.params[..]);
                if let ("Array" | "ReadonlyArray", Some([e])) = (name, args) {
                    return self.array(e, depth + 1);
                }
                // A class with type arguments is that class: one class has one layout whatever
                // its arguments are (`Ev<Button>` is an `Ev`). An alias with them is what it is
                // for any arguments (`Aliases`).
                if let Some(p) = self.classes.get(name).filter(|p| self.hinted_classes.contains(p)) {
                    return Some(Hint::Class(*p));
                }
                if let Some(a) = self.types.aliases.get(name) {
                    return self.hint(a, depth + 1);
                }
                // Another generic (`Map<K, V>`, a generic interface) predicts nothing.
                if args.is_some() {
                    return None;
                }
                if let Some(fields) = self.types.interfaces.get(name) {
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
                let fields: Vec<Member> = l.members.iter().filter_map(prop_signature).collect();
                self.object(&fields, depth + 1)
            }
            TsType::TsUnionOrIntersectionType(TsUnionOrIntersectionType::TsUnionType(u)) => {
                let hints: Vec<Hint> = u.types.iter().filter_map(|m| self.hint(m, depth + 1)).collect();
                union_hint(hints)
            }
            _ => None,
        }
    }

    /// The hint of an array whose elements are `e`: `f64` / `i32` (a dense array), a class whose
    /// instances are predicted (its instances), an object type (its objects), or anything else (an
    /// array: its `length`).
    fn array(&self, e: &TsType, depth: usize) -> Option<Hint> {
        match self.num(e, depth) {
            Some(k) => Some(Hint::DenseArray(k)),
            None => match self.hint(e, depth) {
                Some(Hint::Class(p)) => Some(Hint::ClassArray(p)),
                Some(Hint::Object(props)) => Some(Hint::ObjectArray(props)),
                _ => Some(Hint::Array),
            },
        }
    }

    /// `f64` / `i32`, by name or through an alias.
    fn num(&self, t: &TsType, depth: usize) -> Option<NumType> {
        self.types.num(t, depth)
    }

    /// The hint of an object type: each property's. A property declared `f64` / `i32` and not
    /// optional is a contract (`Hint::Typed`: docs/language.md, "Typed fields"), an optional one a
    /// hint.
    fn object(&self, fields: &[Member], depth: usize) -> Option<Hint> {
        let fields: Vec<(String, Hint)> = fields
            .iter()
            .filter_map(|m| {
                let h = match self.num(&m.ty, depth) {
                    Some(k) if !m.optional => Hint::Typed(k),
                    _ => self.field_hint(&m.ty, depth)?,
                };
                Some((m.name.clone(), h))
            })
            .collect();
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
            TsType::TsTypeRef(r) => match &r.type_name {
                TsEntityName::Ident(id) => {
                    (r.type_params.is_none() && matches!(id.sym.as_str(), "f64" | "i32")) || self.types.aliases.get(id.sym.as_str()).is_some_and(|a| self.number(a, depth + 1))
                }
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

/// What a union predicts: its one member that is an instance (a class's, an object
/// type's), else its one member of any other hint (`Vec3Like = Vec3 | readonly [number, number,
/// number] | number[]` is a `Vec3`).
pub(in crate::compile) fn union_hint(hints: Vec<Hint>) -> Option<Hint> {
    let (inst, other): (Vec<Hint>, Vec<Hint>) = hints.into_iter().partition(|h| matches!(h, Hint::Class(_) | Hint::Object(_)));
    // An object type that says only which properties are numbers (`{ x: number; m: number }`)
    // yields to a class beside it: `P | { x: number; m: number }` is a `P`, as it was before
    // numbers were hints.
    let (plain, inst): (Vec<Hint>, Vec<Hint>) = inst.into_iter().partition(|h| matches!(h, Hint::Object(ps) if ps.iter().all(|(_, h)| matches!(h, Hint::Number | Hint::Typed(_)))));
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
pub(super) fn prop_signature(m: &TsTypeElement) -> Option<Member> {
    let TsTypeElement::TsPropertySignature(p) = m else { return None };
    let Expr::Ident(id) = &*p.key else { return None };
    Some(Member { name: id.sym.to_string(), ty: (*p.type_ann.as_ref()?.type_ann).clone(), optional: p.optional })
}

impl Annotations {
    /// The hint of a function's declared result `t`, at `at` where the function starts.
    fn result(&mut self, at: BytePos, t: Option<&TsTypeAnn>) {
        let Some(t) = t else { return };
        let t = erase(&t.type_ann, &self.scope.0);
        if let Some(h) = self.field_hint(&t, 0) {
            if matches!(h, Hint::Object(_)) {
                self.result_types.push((at, t.into_owned()));
            }
            self.results.push((at, h));
        }
    }
}

impl Visit for Annotations {
    fn visit_binding_ident(&mut self, b: &BindingIdent) {
        if let Some(t) = &b.type_ann
            && let Some(h) = self.field_hint(&erase(&t.type_ann, &self.scope.0), 0)
        {
            self.bindings.push((b.id.span.lo, h));
        }
    }
    fn visit_class(&mut self, c: &Class) {
        let n = self.scope.enter(c.type_params.as_deref());
        c.visit_children_with(self);
        self.scope.0.truncate(n);
    }
    fn visit_function(&mut self, f: &Function) {
        let n = self.scope.enter(f.type_params.as_deref());
        self.result(f.span.lo, f.return_type.as_deref());
        f.visit_children_with(self);
        self.scope.0.truncate(n);
    }
    fn visit_arrow_expr(&mut self, a: &ArrowExpr) {
        let n = self.scope.enter(a.type_params.as_deref());
        self.result(a.span.lo, a.return_type.as_deref());
        a.visit_children_with(self);
        self.scope.0.truncate(n);
    }
}

/// The type aliases and the interfaces a module declares, by name (and the type parameters in
/// scope where the visit is, which are none of them: `erase`).
pub(super) struct Aliases(HashMap<String, TsType>, HashMap<String, Vec<Member>>, TypeScope);

impl Visit for Aliases {
    /// An alias with type parameters is what it is for any arguments, its parameters anything:
    /// `Surface<T> = Ev<T>` is an `Ev`, `Itself<T> = T` nothing.
    fn visit_ts_type_alias_decl(&mut self, d: &TsTypeAliasDecl) {
        let n = self.2.enter(d.type_params.as_deref());
        self.0.insert(d.id.sym.to_string(), erase(&d.type_ann, &self.2.0).into_owned());
        self.2.0.truncate(n);
    }
    /// (An interface with type parameters is left out: what its members are depends on them.)
    fn visit_ts_interface_decl(&mut self, d: &TsInterfaceDecl) {
        if d.type_params.is_none() && d.extends.is_empty() {
            let scope = &self.2.0;
            let members = d.body.body.iter().filter_map(prop_signature).map(|m| Member { ty: erase(&m.ty, scope).into_owned(), ..m }).collect();
            self.1.insert(d.id.sym.to_string(), members);
        }
    }
    fn visit_class(&mut self, c: &Class) {
        let n = self.2.enter(c.type_params.as_deref());
        c.visit_children_with(self);
        self.2.0.truncate(n);
    }
    fn visit_function(&mut self, f: &Function) {
        let n = self.2.enter(f.type_params.as_deref());
        f.visit_children_with(self);
        self.2.0.truncate(n);
    }
    fn visit_arrow_expr(&mut self, a: &ArrowExpr) {
        let n = self.2.enter(a.type_params.as_deref());
        a.visit_children_with(self);
        self.2.0.truncate(n);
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
pub(in crate::compile) fn inert(s: &Stmt) -> bool {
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
pub(in crate::compile) fn inert_expr(e: &Expr) -> bool {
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

/// The module-level functions an object literal passed to may be made in the layout of its
/// parameter's type (docs/objects.md, "Literal layouts"): a function declaration, or a `const` /
/// `let` initialised with an arrow or a function expression, declared once and never assigned by
/// the module (`infer::module_writes`), so that a call of its name where no local of the name is
/// between calls it. Each one's parameters: a plain one's place and annotation.
pub(super) fn arg_places(stmts: &[Stmt]) -> HashMap<String, Vec<Option<(BytePos, Option<TsType>)>>> {
    let place = |p: &Pat| match p {
        Pat::Ident(id) => Some((id.id.span.lo, id.type_ann.as_deref().map(|t| (*t.type_ann).clone()))),
        _ => None,
    };
    let mut found: Vec<(String, Vec<Option<(BytePos, Option<TsType>)>>)> = Vec::new();
    for st in stmts {
        match st {
            Stmt::Decl(Decl::Fn(f)) => found.push((f.ident.sym.to_string(), f.function.params.iter().map(|p| place(&p.pat)).collect())),
            Stmt::Decl(Decl::Var(v)) if v.kind != VarDeclKind::Var => {
                for d in &v.decls {
                    let (Pat::Ident(id), Some(init)) = (&d.name, &d.init) else { continue };
                    let params = match unparen(init) {
                        Expr::Arrow(a) => a.params.iter().map(place).collect(),
                        Expr::Fn(f) => f.function.params.iter().map(|p| place(&p.pat)).collect(),
                        _ => continue,
                    };
                    found.push((id.id.sym.to_string(), params));
                }
            }
            _ => {}
        }
    }
    if found.is_empty() {
        return HashMap::new();
    }
    let written = crate::compile::infer::module_writes(stmts);
    let mut seen: HashMap<String, usize> = HashMap::new();
    for (n, _) in &found {
        *seen.entry(n.clone()).or_default() += 1;
    }
    found.into_iter().filter(|(n, _)| seen[n] == 1 && !written.contains(n)).collect()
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
    /// What the compile knows of the module's classes, its predictions and its helpers
    /// (`stmts`: the module's statements, as `module` compiles them).
    pub(in crate::compile) fn prepare_structs(&mut self, stmts: &[Stmt]) {
        let mut s = Structs::default();
        let table = self.table.types().clone();
        let mut found = {
            let mut v = Classes(Vec::new(), TypeScope::default());
            stmts.visit_with(&mut v);
            v.0
        };
        let mut aliases = Aliases(HashMap::new(), HashMap::new(), TypeScope::default());
        stmts.visit_with(&mut aliases);
        // The annotations of a script read by name (a bundler's tree has none left).
        let class_names: HashMap<String, BytePos> = found.iter().filter_map(|c| Some((c.name.clone()?, c.pos))).collect();
        let mut read = Annotations {
            classes: class_names,
            types: TypeNames { aliases: aliases.0, interfaces: aliases.1 },
            hinted_classes: HashSet::new(),
            bindings: Vec::new(),
            results: Vec::new(),
            result_types: Vec::new(),
            scope: TypeScope::default(),
        };
        // The fields of a class declared `f64` / `i32` that keep that contract (docs/language.md,
        // "Typed fields"): a bundler's struct class's listed ones, the table's (a bundler's tree
        // has no annotations left), else the annotations'.
        for c in found.iter_mut() {
            if c.pos.is_dummy() || self.table.is_dropped(c.pos) {
                c.contracts.clear();
                continue;
            }
            if let Some(f) = table.field_types.get(&c.pos) {
                c.contracts = table_contracts(&c.values, c.whole, f);
                if self.table.mode == Mode::Lenient {
                    s.hinted.insert(c.pos);
                }
            }
            if !c.contracts.is_empty() {
                s.field_kinds.insert(c.pos, c.contracts.clone());
            }
        }
        // What a class's instance is predicted to have: its fields' hints (the table's, else the
        // annotations'), and its typed fields and those of the classes it extends that the module
        // declares, with their slots where the compile guesses them (`chain_of`; each read proves
        // its slot at run time). A heritage is the class of that name where the module never
        // assigns it (`Bases`). A field declared with a class is predicted its
        // instance where that class's instances are predicted something: found again until no
        // class is added.
        let mut declared = Declared(HashMap::new());
        stmts.visit_with(&mut declared);
        let written = crate::compile::infer::module_writes(stmts);
        let named = || found.iter().enumerate().filter_map(|(k, c)| Some((c.bound.as_deref()?, k))).filter(|(n, _)| !written.contains(*n));
        let mut top_at = top_classes(stmts);
        top_at.retain(|at| !at.is_dummy());
        let by_name = Bases {
            top: named().filter(|(_, k)| top_at.contains(&found[*k].pos)).collect(),
            once: named().filter(|(n, _)| declared.0.get(*n) == Some(&1)).collect(),
            top_at,
        };
        // Each class's own field hints (the table's, else its annotations'), for the chains below.
        let own_hints = |c: &Found, read: &Annotations| -> Vec<(String, Hint)> {
            match table.field_hints.get(&c.pos) {
                Some(f) => f.clone(),
                None => c.typed.iter().filter_map(|(n, t)| Some((n.clone(), read.field_hint(t, 0)?))).collect(),
            }
        };
        let mut class_hints: Vec<ClassHints> = Vec::new();
        for _ in 0..8 {
            class_hints.clear();
            for (k, c) in found.iter().enumerate() {
                if c.pos.is_dummy() {
                    continue;
                }
                // The hints, methods and getters of the classes it extends that the module declares
                // are its instances' too, the nearest class's first (a field a subclass declares
                // again has its own hint): `this.pos.x` in a subclass's method of a field its base
                // class declares.
                let chain = chain(&found, k, &by_name);
                let mut hints: Vec<(String, Hint)> = Vec::new();
                let mut methods: HashMap<String, BytePos> = HashMap::new();
                let mut getters: HashMap<String, BytePos> = HashMap::new();
                let mut statics: HashMap<String, BytePos> = HashMap::new();
                for &j in &chain {
                    for (n, at) in &found[j].statics {
                        statics.entry(n.clone()).or_insert(*at);
                    }
                    for (n, h) in own_hints(&found[j], &read) {
                        if !hints.iter().any(|(m, _)| *m == n) {
                            hints.push((n, h));
                        }
                    }
                    for (n, at) in &found[j].methods {
                        methods.entry(n.clone()).or_insert(*at);
                    }
                    for (n, at) in &found[j].getters {
                        getters.entry(n.clone()).or_insert(*at);
                    }
                }
                let layout = chain_of(&found, k, &by_name);
                let typed: Vec<(String, usize, Ty)> = layout.iter().enumerate().filter(|(_, (_, t))| *t != Ty::Dyn).map(|(slot, (n, t))| (n.clone(), slot, *t)).collect();
                // A typed field, its own or of a class it extends, is read as a number where it is
                // not proved one.
                for n in c.contracts.iter().map(|(n, _)| n).chain(typed.iter().map(|(n, _, _)| n)) {
                    if !hints.iter().any(|(m, _)| m == n) {
                        hints.push((n.clone(), Hint::Number));
                    }
                }
                // A class with nothing declared of its instances but static methods of a number
                // type (a namespace of functions: `Mathf.lerp`) has its entry for those.
                if !hints.is_empty() || !typed.is_empty() || !statics.is_empty() {
                    let layout = layout.iter().enumerate().map(|(slot, (n, t))| (n.clone(), slot, *t)).collect();
                    class_hints.push(ClassHints { pos: c.pos, hints, typed, layout, methods, getters, statics });
                }
            }
            let now: HashSet<BytePos> = class_hints.iter().map(|h| h.pos).collect();
            if now == read.hinted_classes {
                break;
            }
            read.hinted_classes = now;
        }
        // Their objects first (a field may name another such class), then the fields' predictions.
        for h in &class_hints {
            s.typed_fields |= !h.typed.is_empty();
            s.objs.push(ObjInfo {
                fields: Vec::new(),
                nums: HashSet::new(),
                methods: h.methods.clone(),
                getters: h.getters.clone(),
                statics: h.statics.clone(),
                typed: h.typed.clone(),
                kinds: Vec::new(),
                layout: h.layout.clone(),
            });
            s.class_obj.insert(h.pos, s.objs.len() - 1);
        }
        for h in &class_hints {
            let fields = h.hints.iter().map(|(n, hint)| (n.clone(), s.pred_of_hint(hint))).filter(|(_, p)| !matches!(p, Pred::None | Pred::Num)).collect();
            let i = s.class_obj[&h.pos];
            s.objs[i].fields = fields;
            s.objs[i].nums = h.hints.iter().filter(|(_, hint)| matches!(hint, Hint::Number | Hint::Typed(_))).map(|(n, _)| n.clone()).collect();
            if self.table.mode == Mode::Lenient && table.field_hints.contains_key(&h.pos) {
                s.hinted.insert(h.pos);
            }
        }
        // The table's hints.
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
        read.hinted_classes = s.class_obj.keys().copied().collect();
        let mut a = read;
        stmts.visit_with(&mut a);
        let (bindings, results) = (core::mem::take(&mut a.bindings), core::mem::take(&mut a.results));
        // What the rules of a literal made in a typed layout read of its type (a module as written).
        s.result_types = core::mem::take(&mut a.result_types).into_iter().collect();
        s.types = core::mem::take(&mut a.types);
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
            s.dense_callees = crate::compile::fresh::dense_callees(stmts, &s, &param_ty, self.infer_on);
        }
        // The methods' declared results: the table's, else the annotations'.
        for c in &found {
            for (at, t) in &c.results {
                s.method_results.insert(*at, *t);
            }
            for at in c.methods.values().chain(c.getters.values()).chain(c.statics.values()) {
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
        if s.objs.iter().any(|o| !o.kinds.is_empty()) {
            s.arg_places = arg_places(stmts);
        }
        let mut news = TypedNews(false);
        stmts.visit_with(&mut news);
        s.typed_news = news.0;
        self.structs = s;
    }
}
