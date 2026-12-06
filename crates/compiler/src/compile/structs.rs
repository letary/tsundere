//! Struct classes (docs/language.md, "Struct classes") and the other predictions of what a value is
//! (docs/language.md, "Dense arrays"): a class that implements the SDK's `Struct` and declares its
//! fields `f64` / `i32` has one shape for life, each field in an inline slot that always holds a
//! number of its kind (`tsundere_core::structs`); an array of the dense kind `f64` / `i32` holds
//! numbers of that kind only, with no hole (`tsundere_core::dense`). This module owns what the
//! compiler knows of them and the code it makes from that:
//!
//! - **The struct classes** (`Structs`): from a bundler's table (`TypeTable::structs`, by where each
//!   class's node starts) or from the module's own annotations (`implements Struct`, `x: f64`),
//!   with their instance methods (for the predictions of their results). `class.rs` compiles one:
//!   its constructor's proto lists the fields (`Proto::struct_fields`), its fields without an
//!   initialiser define nothing (a slot starts as 0), its prototype is closed once its members are
//!   defined (`ClassClose`).
//! - **The predictions** (`Pred`): where the program says a value is probably a struct: a variable
//!   or a parameter declared with the class, or with a union that has it as a member, a `let` /
//!   `const` initialised with such a value, `new C(...)`, `this` in the class's own methods, the
//!   result of a function or a method declared to return the class. The same places declared with
//!   another hint (`table::Hint`) predict it: a dense array (`f64[]`, `i32[]`, `Array<f64>`), a
//!   typed array (`Float32Array` ...), an array of struct instances (`Vec3[]`, whose element is
//!   predicted the class), an instance of an ordinary class whose fields are declared with hints or
//!   an object of an annotated type (whose property is then predicted: a member receiver,
//!   `this.vel` of `this.vel.x`). A prediction is a hint and never a type: a program where
//!   TypeScript lied computes what it computes untyped.
//! - **Guarded reads** (`guard_of`): `p.x` (a field of the predicted class, `p` a receiver that can
//!   be read again: `this` or a variable, or a member receiver), `p.x ?? e` (on a struct the field
//!   is a number, so `e` never runs) and `h(p)` where `h` is a module-level helper `(p) => p.x ??
//!   e` (`helpers`): one instruction, `GetFieldF` / `GetFieldW`, that reads the slot when the
//!   receiver's shape is a struct's with that field there, and jumps to its miss otherwise. An
//!   element of a predicted dense or typed array, `a[i]` (`elem_of`: `GetElemF` / `GetElemW`,
//!   `GetTypedF` / `GetTypedW`), with an index that is a literal, typed or a variable, and a dense
//!   array's `a.length` (`GetLenW`) are the same kind of leaf.
//! - **Member receivers** (`member_recv`): the receiver of a guarded read may itself be read: a
//!   predicted object's property (`GetFieldV`, an own data property in an inline slot), an element
//!   of an array of struct instances (`GetElemV`), a field helper's call on a predicted object
//!   whose field is predicted (`arr(m)`: `GetFieldV`, then a miss where it is nullish, which the
//!   helper's `??` would see). Each misses where the program's code could run (an accessor, a
//!   proxy, a hole), so a region still runs no code before its last guard, and a getter on the
//!   path runs in the code as written, once.
//! - **Regions** (`region`): a tree of typed operations whose leaves are guarded reads, literals
//!   and typed variables (`spec_walk`), compiled once typed (the unchecked instructions of the
//!   declared types) and once as written; every guard's miss jumps to the start of the second
//!   copy. A region has no effect before its last guard (it reads variables and fields, computes),
//!   so starting it again from the top computes exactly what the code as written does. Its value
//!   leaves it as a value (a double or an int32 on the typed path), or converted by a gate.
//! - **Guarded writes** (`field_store`, `elem_store`): `p.x = e` / `p.x op= e`, `a[i] = e` / `a[i]
//!   op= e` where the value is such a tree: computed typed and written with `SetFieldF` /
//!   `SetFieldW`, `SetElemF` / `SetElemW`, `SetTypedF` / `SetTypedW`, whose miss is the generic
//!   write of the same value; a guard's miss in the value runs the assignment as written. The
//!   receiver (and the index) are evaluated first, once, as JS evaluates them. With nothing guarded
//!   in the value (a typed local, a literal), `a[i] = e` is one instruction, `SetNumF` /
//!   `SetNumW` (`elem_store_num`), whose slow path is the generic write: no region, no miss.
//! - **Dense stores** (`dense_store`): a variable, a class's field or a function's result declared
//!   `f64[]` / `i32[]` makes the array stored into it dense, in place (`ToDense`): a literal, `new
//!   Array(n)` (its holes 0), what a method returned. A parameter so declared is a prediction
//!   only: the caller's array is the caller's.
//!
//! The rules, errors at their place in a module as written (a strict compile, `check`); a lenient
//! compile (`compile_tree`) drops a struct class whose rules do not hold (it is compiled as an
//! ordinary class) and does not look for the others: every field is `f64` or `i32`, under a plain
//! name; the class neither extends nor is extended; and, where the compiler can see them, no
//! `delete` of a field of a predicted struct and no assignment to `C.prototype.m`. A dense array
//! has no hole: `delete a[i]`, `a[a.length + k] = e` (`k` a positive literal) and `a.length = n`
//! past the length of the literal it was made with are errors where `a` is declared so, and so
//! is a literal of such a place with an element that is no number or a hole. What is not visible
//! fails at run time (`tsundere_core::structs`, `tsundere_core::dense`). (Private members are a
//! struct's as any class's: an internal key keeps the shape a struct's.)

use std::collections::{HashMap, HashSet};

use swc_common::{BytePos, Span, Spanned};
use swc_ecma_ast::*;
use swc_ecma_visit::{Visit, VisitWith};
use tsundere_core::build::intern;
use tsundere_core::opcode::{Op, enc_abc};

use super::expr::{const_num, unparen};
use super::scope::{Binding, Kind};
use super::table::{Hint, Mode, NumType, TypedArray};
use super::typed::{ETy, Ty, ann_ty, bin_ty};
use super::{Compiler, Patch, R};

/// What a binding or an expression is predicted to hold (see the module comment).
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(super) enum Pred {
    #[default]
    None,
    /// An instance of the struct class.
    Inst(usize),
    /// The same, inferred from the value a `let` / `const` starts with (no declaration says it:
    /// the rules do not hold the program to it).
    Likely(usize),
    /// The struct class itself (its constructor).
    Class(usize),
    /// A function whose result is predicted `Structs::results` at its node's place.
    Returns(BytePos),
    /// A dense array of numbers of the kind (`F64` / `I32`); `true`: a variable declared so,
    /// whose stores make the array dense (`dense_store`).
    Dense(Ty, bool),
    /// An array whose elements are instances of the struct class.
    Elems(usize),
    /// A typed array of the element type.
    Typed(TypedArray),
    /// An object whose properties are predicted `Structs::objs[i]`.
    Obj(usize),
    /// A class (not a struct) whose instances are `Obj(i)`.
    ObjClass(usize),
    /// A number by its declaration (`Hint::Number`: a variable, a parameter or a result declared
    /// `number`): read as one in a converting tree (`convert::num_read`). No type: the place
    /// holds any value.
    Num,
}

/// A struct class of this compile.
pub(super) struct StructInfo {
    pub(super) pos: BytePos,
    /// Its fields in slot order, each with its kind (`Dyn`: a reference, a field declared with a
    /// hint; `None`: declared neither `f64` nor `i32` nor with a hint).
    pub(super) fields: Vec<(String, Option<Ty>)>,
    /// What its reference fields are predicted to hold (`pos: Vec3`, `m: f64[]`).
    refs: HashMap<String, Pred>,
    /// Its instance methods: where each one's `Function` starts (its result's prediction).
    pub(super) methods: HashMap<String, BytePos>,
}

/// An object whose properties are predicted: an instance of a class with fields declared with
/// hints, or an object of an annotated type.
pub(super) struct ObjInfo {
    fields: Vec<(String, Pred)>,
    /// The properties declared numbers (`Hint::Number`): read as numbers in a converting tree
    /// (`convert::num_prop`).
    pub(super) nums: HashSet<String>,
    /// A class's instance methods (their results' predictions).
    pub(super) methods: HashMap<String, BytePos>,
}

/// A module-level helper that reads one field of what it is given: `(p) => p.x ?? e`.
struct Helper {
    field: String,
    /// Its statement among the module's: a call made before it ran must not be folded.
    index: usize,
    /// A function declaration, made before any statement runs.
    hoisted: bool,
    /// Made before any code of the module can run (`inert` statements up to its own): no call of
    /// it, wherever it is, can come first.
    early: bool,
}

/// What a compile knows of the module's struct classes and predictions.
#[derive(Default)]
pub(super) struct Structs {
    pub(super) list: Vec<StructInfo>,
    /// Each struct class by where its node starts.
    pub(super) at: HashMap<BytePos, usize>,
    /// Each class declaration's name that is a struct's (a type name of the annotations).
    names: HashMap<String, usize>,
    /// The objects whose properties are predicted (`Pred::Obj`).
    pub(super) objs: Vec<ObjInfo>,
    /// The declared number type of each method's result (`f64` / `i32`), by where its function
    /// starts: a converting tree reads a call of it as a number (`convert::numeric_call`).
    pub(super) method_results: HashMap<BytePos, Ty>,
    /// Each class (not a struct) with fields declared with hints, by where its node starts: its
    /// `objs` entry.
    pub(super) class_obj: HashMap<BytePos, usize>,
    /// The predicted bindings, by where their names start, and functions' results, by where their
    /// nodes start.
    bindings: HashMap<BytePos, Pred>,
    results: HashMap<BytePos, Pred>,
    /// The entries of those that are a bundler's hints (`TypeTable::hints`, `result_hints`): taken,
    /// they count as `hinted`, the others as `taken`.
    from_hints: HashSet<BytePos>,
    helpers: HashMap<String, Helper>,
    /// The module's statement being compiled, and whether it is a function declaration's
    /// hoisting (`stmt::declarations`).
    pub(super) top: Option<(usize, bool)>,
    /// What the compile made (`TableReport`).
    pub(super) taken: HashSet<BytePos>,
    pub(super) hinted: HashSet<BytePos>,
    pub(super) compiled: usize,
    pub(super) reads: usize,
    pub(super) writes: usize,
    pub(super) folded: usize,
    pub(super) synthetic: usize,
    /// The reads a bundler made on a predicted struct that stay property reads (alone in untyped
    /// code: no region forms, and the property cache serves them as fast).
    pub(super) synthetic_lone: usize,
    pub(super) dense_stores: usize,
    pub(super) elem_reads: usize,
    pub(super) elem_writes: usize,
    pub(super) member_reads: usize,
    /// The locals the inference typed (`infer`), the converting reads it made (`convert`), and the
    /// regions made (`region`, a guarded write's): each carries the code as written.
    pub(super) inferred: usize,
    pub(super) conv_reads: usize,
    pub(super) regions: usize,
    /// The `a.length = n` (by where they start) that make holes in a variable declared `f64[]` /
    /// `i32[]` where the module shows it (`short_lengths`).
    pub(super) short_lengths: HashSet<BytePos>,
    /// The module's functions and classes whose parameters take arrays made dense where they are
    /// made (`fresh`).
    pub(super) dense_callees: super::fresh::DenseCallees,
}

impl Structs {
    /// The fields of the class at `pos` declared `f64[]` / `i32[]` (a struct's references, a hinted
    /// class's fields), with their kinds.
    pub(super) fn dense_fields(&self, pos: BytePos) -> Vec<(String, Ty)> {
        let dense = |p: &Pred| match p {
            Pred::Dense(k, _) => Some(*k),
            _ => None,
        };
        if let Some(id) = self.at.get(&pos) {
            return self.list[*id].refs.iter().filter_map(|(n, p)| Some((n.clone(), dense(p)?))).collect();
        }
        match self.class_obj.get(&pos) {
            Some(i) => self.objs[*i].fields.iter().filter_map(|(n, p)| Some((n.clone(), dense(p)?))).collect(),
            None => Vec::new(),
        }
    }

    /// Whether the compile predicts anything at all: else no region is looked for.
    fn any(&self) -> bool {
        !self.list.is_empty() || !self.bindings.is_empty() || !self.results.is_empty() || !self.objs.is_empty()
    }

    /// The prediction a hint makes in this compile (a struct class the compile does not have, an
    /// object type with nothing predicted, predict nothing).
    fn pred_of_hint(&mut self, h: &Hint) -> Pred {
        match h {
            Hint::Struct(p) => self.at.get(p).map_or(Pred::None, |s| Pred::Inst(*s)),
            Hint::Class(p) => match self.at.get(p) {
                Some(s) => Pred::Inst(*s),
                None => self.class_obj.get(p).map_or(Pred::None, |i| Pred::Obj(*i)),
            },
            Hint::Object(props) => {
                let nums: HashSet<String> = props.iter().filter(|(_, h)| *h == Hint::Number).map(|(n, _)| n.clone()).collect();
                let fields: Vec<(String, Pred)> = props.iter().map(|(n, h)| (n.clone(), self.pred_of_hint(h))).filter(|(_, p)| !matches!(p, Pred::None | Pred::Num)).collect();
                if fields.is_empty() && nums.is_empty() {
                    return Pred::None;
                }
                self.objs.push(ObjInfo { fields, nums, methods: HashMap::new() });
                Pred::Obj(self.objs.len() - 1)
            }
            Hint::DenseArray(k) => Pred::Dense(k.ty(), false),
            Hint::StructArray(p) => self.at.get(p).map_or(Pred::None, |s| Pred::Elems(*s)),
            Hint::TypedArray(t) => Pred::Typed(*t),
            // A property's is kept by name (`ObjInfo::nums`).
            Hint::Number => Pred::Num,
        }
    }
}

/// A guarded field read (`guard_of`).
pub(super) struct Guard<'a> {
    pub(super) recv: &'a Expr,
    pub(super) field: String,
    pub(super) slot: usize,
    pub(super) kind: Ty,
    /// A `??` or a helper's call, which the read replaces.
    pub(super) folded: bool,
    /// A read the bundler made (no place in the sources: chisel's fusion writes `v.x` for the
    /// chains it lowers).
    pub(super) synthetic: bool,
}

/// A guarded element read (`elem_of`): an element of a dense or a typed array, or a dense
/// array's length (`index` none).
pub(super) struct ElemGuard<'a> {
    pub(super) recv: &'a Expr,
    pub(super) index: Option<&'a Expr>,
    pub(super) kind: Ty,
    op: Op,
}

/// A receiver read inside a region (`member_recv`).
enum MemberRecv<'a> {
    /// `o.f`: an own data property in an inline slot.
    Field(&'a Expr, String),
    /// `a[i]`: an element of an array without holes.
    Elem(&'a Expr, &'a Expr),
    /// `h(o)`, `h` a field helper: `o.f`, a miss where it is nullish.
    Helper(&'a Expr, String),
}

/// A class of the module, at any depth: what the struct table needs of it.
struct Found {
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

struct Classes(Vec<Found>);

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
fn implements_struct(c: &Class) -> bool {
    c.implements.iter().any(|i| matches!(&*i.expr, Expr::Ident(id) if id.sym == "Struct") && i.type_args.is_none())
}

/// The instance fields of a class as written: each one's name (none for a key that is not a plain
/// name) and its declared kind.
fn written_fields(c: &Class) -> Vec<(Option<String>, Ty, Span)> {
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
fn helper_field(body: &Expr, p: &str) -> Option<String> {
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
fn helper_of(params: &[Pat], body: Option<&Expr>) -> Option<String> {
    let ([Pat::Ident(p)], Some(body)) = (params, body) else { return None };
    helper_field(body, p.id.sym.as_str())
}

/// The hints a module's own annotations give (a script: a bundler's tree has none left), read by
/// name as `f64` is: each binding and result declared with a type that is a hint's, through the
/// module's type aliases, interfaces and unions.
struct Annotations<'s> {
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

    /// The hint of an array whose elements are `e`: `f64` / `i32` (a dense array) or a struct
    /// class (its instances).
    fn array(&self, e: &TsType, depth: usize) -> Option<Hint> {
        match self.num(e, depth) {
            Some(k) => Some(Hint::DenseArray(k)),
            None => match self.hint(e, depth)? {
                Hint::Struct(p) => Some(Hint::StructArray(p)),
                _ => None,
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
pub(super) fn union_hint(hints: Vec<Hint>) -> Option<Hint> {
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
fn prop_signature(m: &TsTypeElement) -> Option<(String, TsType)> {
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
struct Aliases(HashMap<String, TsType>, HashMap<String, Vec<(String, TsType)>>);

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

impl Compiler {
    /// What the compile knows of the module's struct classes, its predictions and its helpers
    /// (`stmts`: the module's statements, as `module` compiles them).
    pub(super) fn prepare_structs(&mut self, stmts: &[Stmt]) {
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
            let param_ty = |id: &BindingIdent| match super::typed::ann_ty(id.type_ann.as_deref()) {
                Ty::Dyn => self.table_ty(id.id.span.lo),
                t => t,
            };
            s.dense_callees = super::fresh::dense_callees(stmts, &s, &param_ty);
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
        self.structs = s;
    }

    /// The struct class `c` is, in this compile.
    pub(super) fn struct_of_class(&self, c: &Class) -> Option<usize> {
        self.structs.at.get(&c.span.lo).copied()
    }

    /// What `this` is predicted to be in the instance methods of the class `c`: an instance of it
    /// (a struct class's, or one with fields declared with hints).
    pub(super) fn this_pred(&self, c: &Class, sid: Option<usize>) -> Pred {
        match sid {
            Some(s) => Pred::Inst(s),
            None => self.structs.class_obj.get(&c.span.lo).map_or(Pred::None, |i| Pred::Obj(*i)),
        }
    }

    /// What the class `c`'s binding is predicted to be: a struct class, or a class whose
    /// instances' fields are predicted.
    pub(super) fn class_pred(&self, c: &Class, sid: Option<usize>) -> Pred {
        match sid {
            Some(s) => Pred::Class(s),
            None => self.structs.class_obj.get(&c.span.lo).map_or(Pred::None, |i| Pred::ObjClass(*i)),
        }
    }

    /// The fields of the struct `s` (`Proto::struct_fields`), when every one has a kind.
    pub(super) fn struct_fields(&self, s: usize) -> Option<Vec<(u32, tsundere_core::Ty)>> {
        self.structs.list[s].fields.iter().map(|(n, t)| Some((intern(n), t.as_ref()?.to_vm()))).collect()
    }

    /// The prediction of a binding (by where its name starts) or of a function's result (by where
    /// its node starts), noted as taken.
    pub(super) fn predicted(&mut self, at: BytePos, result: bool) -> Pred {
        let map = if result { &self.structs.results } else { &self.structs.bindings };
        let Some(p) = map.get(&at).copied() else { return Pred::None };
        if self.structs.from_hints.contains(&at) {
            self.structs.hinted.insert(at);
        } else if matches!(p, Pred::Inst(_)) {
            self.structs.taken.insert(at);
        }
        p
    }

    /// Notes that the tree has the function whose result is predicted at `at` (a method, a function
    /// expression: `pred_of` reads theirs).
    pub(super) fn note_result(&mut self, at: BytePos) {
        if self.structs.results.contains_key(&at) {
            if self.structs.from_hints.contains(&at) {
                self.structs.hinted.insert(at);
            } else {
                self.structs.taken.insert(at);
            }
        }
    }

    /// What a function declaration's binding is predicted to be: a function whose result is.
    pub(super) fn fn_pred(&mut self, f: &Function) -> Pred {
        match self.predicted(f.span.lo, true) {
            Pred::None => Pred::None,
            _ => Pred::Returns(f.span.lo),
        }
    }

    /// The prediction of the binding `id` declares (`ann`: its annotation), or (`init`) of the
    /// value it starts with when it declares no type. `variable`: a variable (a parameter's
    /// declaration predicts, it does not convert: see "Dense stores").
    pub(super) fn binding_pred(&mut self, id: &Ident, ann: Option<&TsTypeAnn>, init: Option<&Expr>, variable: bool) -> Pred {
        match self.predicted(id.span.lo, false) {
            Pred::Dense(k, _) => return Pred::Dense(k, variable),
            Pred::None => {}
            p => return p,
        }
        if ann.is_some() {
            return Pred::None;
        }
        match init.map(|e| self.pred_of(e)) {
            Some(Pred::Inst(s) | Pred::Likely(s)) => Pred::Likely(s),
            Some(Pred::Dense(k, _)) => Pred::Dense(k, false),
            Some(p) => p,
            None => Pred::None,
        }
    }

    /// Gives the binding `name`, the innermost one of the function being compiled, `p`.
    pub(super) fn set_pred(&mut self, name: &str, p: Pred) {
        if p == Pred::None {
            return;
        }
        for scope in self.f().scopes.iter_mut().rev() {
            if let Some(l) = scope.iter_mut().rev().find(|l| l.name == name) {
                l.pred = p;
                return;
            }
        }
    }

    /// What `e` is predicted to hold (see the module comment).
    pub(super) fn pred_of(&self, e: &Expr) -> Pred {
        if !self.structs.any() {
            return Pred::None;
        }
        let inst = |s: Option<usize>| s.map_or(Pred::None, Pred::Inst);
        match unparen(e) {
            Expr::This(_) => self.this_fn().class.as_ref().map_or(Pred::None, |c| c.this_pred),
            Expr::Ident(id) => match self.find(id.sym.as_str()).map_or(Pred::None, |(l, _)| l.pred) {
                Pred::Likely(s) => Pred::Inst(s),
                p => p,
            },
            Expr::Class(c) => match self.struct_of_class(&c.class) {
                Some(s) => Pred::Class(s),
                None => self.structs.class_obj.get(&c.class.span.lo).map_or(Pred::None, |i| Pred::ObjClass(*i)),
            },
            Expr::New(n) => match self.pred_of(&n.callee) {
                Pred::Class(s) => Pred::Inst(s),
                Pred::ObjClass(i) => Pred::Obj(i),
                _ => Pred::None,
            },
            Expr::Member(m) => match (self.pred_of(&m.obj), &m.prop) {
                (Pred::Obj(i), MemberProp::Ident(f)) => self.obj_field(i, f.sym.as_str()),
                (Pred::Inst(s), MemberProp::Ident(f)) => self.ref_field(s, f.sym.as_str()),
                (Pred::Elems(s), MemberProp::Computed(_)) => Pred::Inst(s),
                _ => Pred::None,
            },
            Expr::Call(c) => match &c.callee {
                Callee::Expr(f) => match unparen(f) {
                    Expr::Member(m) => {
                        let methods = match self.pred_of(&m.obj) {
                            Pred::Inst(s) => &self.structs.list[s].methods,
                            Pred::Obj(i) => &self.structs.objs[i].methods,
                            _ => return Pred::None,
                        };
                        match &m.prop {
                            MemberProp::Ident(name) => methods.get(name.sym.as_str()).and_then(|at| self.structs.results.get(at)).copied().unwrap_or_default(),
                            _ => Pred::None,
                        }
                    }
                    // A field helper's call on an object whose field is predicted.
                    Expr::Ident(h) if c.args.len() == 1 && c.args[0].spread.is_none() && self.helper_call(h.sym.as_str()).is_some() => {
                        let field = self.helper_call(h.sym.as_str()).unwrap();
                        match self.pred_of(&c.args[0].expr) {
                            Pred::Obj(i) => self.obj_field(i, &field),
                            Pred::Inst(s) => self.ref_field(s, &field),
                            _ => Pred::None,
                        }
                    }
                    other => match self.pred_of(other) {
                        Pred::Returns(at) => self.structs.results.get(&at).copied().map(|p| if let Pred::Dense(k, _) = p { Pred::Dense(k, false) } else { p }).unwrap_or_default(),
                        _ => Pred::None,
                    },
                },
                _ => Pred::None,
            },
            Expr::Arrow(a) => self.structs.results.contains_key(&a.span.lo).then_some(Pred::Returns(a.span.lo)).unwrap_or_default(),
            Expr::Fn(f) => self.structs.results.contains_key(&f.function.span.lo).then_some(Pred::Returns(f.function.span.lo)).unwrap_or_default(),
            Expr::Assign(a) if a.op == AssignOp::Assign => self.pred_of(&a.right),
            // `x ?? y` is mostly `x` (a field helper a minifier inlined: `m.m ?? m`).
            Expr::Bin(b) if b.op == BinaryOp::NullishCoalescing => match self.pred_of(&b.left) {
                Pred::None => self.pred_of(&b.right),
                p => p,
            },
            Expr::Seq(s) => self.pred_of(s.exprs.last().unwrap()),
            Expr::Cond(c) => {
                let p = self.pred_of(&c.cons);
                if p == self.pred_of(&c.alt) { p } else { Pred::None }
            }
            _ => inst(None),
        }
    }

    /// The prediction of the reference field `f` of the struct class `s`.
    fn ref_field(&self, s: usize, f: &str) -> Pred {
        match self.structs.list[s].refs.get(f).copied().unwrap_or_default() {
            Pred::Dense(k, _) => Pred::Dense(k, false),
            p => p,
        }
    }

    /// The prediction of the property `f` of the object `objs[i]`.
    fn obj_field(&self, i: usize, f: &str) -> Pred {
        let p = self.structs.objs[i].fields.iter().find(|(n, _)| n == f).map_or(Pred::None, |(_, p)| *p);
        if let Pred::Dense(k, _) = p { Pred::Dense(k, false) } else { p }
    }

    /// A receiver a guard may read again: `this` or a variable, not in its dead zone.
    fn pure_recv(&self, e: &Expr) -> bool {
        match unparen(e) {
            Expr::This(_) => !self.this_may_be_unbound() && !self.this_fn().is_main(),
            Expr::Ident(id) => {
                let name = id.sym.as_str();
                matches!(self.find(name), Some((l, _)) if l.kind != Kind::Global && !self.is_typed_fn(l.b)) && !self.in_tdz(name)
            }
            _ => false,
        }
    }

    /// A receiver a region reads with no code run (see "Member receivers"): a pure one, or a
    /// member of one.
    fn recv_ok(&self, e: &Expr) -> bool {
        self.pure_recv(e) || self.member_recv(e).is_some()
    }

    /// What `e` is as a member receiver (see the module comment), when it is one whose value is
    /// predicted.
    fn member_recv<'a>(&self, e: &'a Expr) -> Option<MemberRecv<'a>> {
        match unparen(e) {
            Expr::Member(m) => match &m.prop {
                MemberProp::Ident(f) if self.recv_ok(&m.obj) && matches!(self.pred_of(&m.obj), Pred::Obj(_) | Pred::Inst(_)) && self.pred_of(e) != Pred::None => {
                    Some(MemberRecv::Field(&m.obj, f.sym.to_string()))
                }
                MemberProp::Computed(c) if self.recv_ok(&m.obj) && matches!(self.pred_of(&m.obj), Pred::Elems(_)) && self.index_ok(&c.expr) => {
                    Some(MemberRecv::Elem(&m.obj, &c.expr))
                }
                _ => None,
            },
            Expr::Call(c) => {
                let Callee::Expr(callee) = &c.callee else { return None };
                let (Expr::Ident(h), [arg]) = (unparen(callee), &c.args[..]) else { return None };
                if arg.spread.is_some() || !self.recv_ok(&arg.expr) || !matches!(self.pred_of(&arg.expr), Pred::Obj(_) | Pred::Inst(_)) || self.pred_of(e) == Pred::None {
                    return None;
                }
                Some(MemberRecv::Helper(&arg.expr, self.helper_call(h.sym.as_str())?))
            }
            _ => None,
        }
    }

    /// An index a guarded element read takes: a literal, a typed operation (a region's own) or a
    /// variable (read again, no code run).
    fn index_ok(&self, e: &Expr) -> bool {
        const_num(e).is_some() || self.spec_walk(e).is_some_and(|(t, _, _)| t != ETy::Dyn) || self.pure_recv(e) || (matches!(unparen(e), Expr::Bin(_)) && self.plain_arith(e))
    }

    /// The field `field` of what `recv` is predicted to be: its slot and kind.
    fn field_of(&self, recv: &Expr, field: &str) -> Option<(usize, Ty)> {
        let Pred::Inst(s) = self.pred_of(recv) else { return None };
        let fields = &self.structs.list[s].fields;
        let slot = fields.iter().position(|(n, _)| n == field)?;
        // A reference's slot holds any value: no guarded number read.
        fields[slot].1.filter(|k| *k != Ty::Dyn).map(|k| (slot, k))
    }

    /// The guarded field read `e` is, if it is one (see the module comment).
    pub(super) fn guard_of<'a>(&self, e: &'a Expr) -> Option<Guard<'a>> {
        if self.structs.list.is_empty() {
            return None;
        }
        let synthetic = matches!(unparen(e), Expr::Member(m) if m.span.lo.is_dummy());
        let (recv, field, folded): (&Expr, String, bool) = match unparen(e) {
            Expr::Member(m) => match &m.prop {
                MemberProp::Ident(f) => (&m.obj, f.sym.to_string(), false),
                _ => return None,
            },
            Expr::Bin(b) if b.op == BinaryOp::NullishCoalescing => match unparen(&b.left) {
                Expr::Member(m) => match &m.prop {
                    MemberProp::Ident(f) => (&m.obj, f.sym.to_string(), true),
                    _ => return None,
                },
                _ => return None,
            },
            Expr::Call(c) => {
                let Callee::Expr(callee) = &c.callee else { return None };
                let (Expr::Ident(h), [arg]) = (unparen(callee), &c.args[..]) else { return None };
                if arg.spread.is_some() {
                    return None;
                }
                (&arg.expr, self.helper_call(h.sym.as_str())?, true)
            }
            _ => return None,
        };
        let (slot, kind) = self.field_of(recv, &field)?;
        if !self.recv_ok(recv) {
            return None;
        }
        Some(Guard { recv, field, slot, kind, folded, synthetic })
    }

    /// The guarded element read `e` is, if it is one: `a[i]` of a predicted dense or typed array,
    /// a dense array's `a.length`.
    pub(super) fn elem_of<'a>(&self, e: &'a Expr) -> Option<ElemGuard<'a>> {
        let Expr::Member(m) = unparen(e) else { return None };
        let p = self.pred_of(&m.obj);
        if !matches!(p, Pred::Dense(..) | Pred::Typed(_) | Pred::Elems(_)) {
            return None;
        }
        let g = match (&m.prop, p) {
            // Any array's length and a typed array's (`GetLenW`).
            (MemberProp::Ident(f), Pred::Dense(..) | Pred::Typed(_) | Pred::Elems(_)) if f.sym == "length" => ElemGuard { recv: &m.obj, index: None, kind: Ty::I32, op: Op::GetLenW },
            (MemberProp::Computed(c), Pred::Dense(k, _)) => {
                let op = if k == Ty::I32 { Op::GetElemW } else { Op::GetElemF };
                ElemGuard { recv: &m.obj, index: Some(&c.expr), kind: k, op }
            }
            // A typed array's element is read as a double in a region (exact for every type: an
            // int32 one would be widened by the arithmetic around it, an instruction each).
            (MemberProp::Computed(c), Pred::Typed(_)) => ElemGuard { recv: &m.obj, index: Some(&c.expr), kind: Ty::F64, op: Op::GetTypedF },
            _ => return None,
        };
        if g.index.is_some_and(|i| !self.index_ok(i)) || !self.recv_ok(g.recv) {
            return None;
        }
        Some(g)
    }

    /// The field a call of `name` here reads, when `name` is the module's helper and has run
    /// before this call can (a function declaration, or one made before any code ran; else a
    /// statement before the one compiled).
    fn helper_call(&self, name: &str) -> Option<String> {
        let h = self.structs.helpers.get(name)?;
        let (l, _) = self.find(name)?;
        if !matches!(l.b, Binding::Slot(_)) || l.kind == Kind::Global {
            return None;
        }
        let ran = h.hoisted || h.early || matches!(self.structs.top, Some((i, false)) if i > h.index);
        ran.then(|| h.field.clone())
    }

    /// The guards a region needs to read the receiver `e` (one per member receiver on its path).
    fn recv_guards(&self, e: &Expr) -> usize {
        match self.member_recv(e) {
            Some(MemberRecv::Field(o, _) | MemberRecv::Helper(o, _)) => 1 + self.recv_guards(o),
            Some(MemberRecv::Elem(o, i)) => 1 + self.recv_guards(o) + self.spec_walk(i).map_or(0, |(_, g, _)| g),
            None => 0,
        }
    }

    /// The type of `e` as a region (see the module comment), with how many guards it has and
    /// whether one of them replaces more than a read (a helper's call, a `??`): `None` for what
    /// cannot be in one.
    fn spec_walk(&self, e: &Expr) -> Option<(ETy, usize, bool)> {
        if let Some(g) = self.guard_of(e) {
            return Some((g.kind.into(), 1 + self.recv_guards(g.recv), g.folded));
        }
        if let Some(g) = self.elem_of(e) {
            let ix = g.index.and_then(|i| self.spec_walk(i)).map_or(0, |(_, g, _)| g);
            return Some((g.kind.into(), 1 + ix + self.recv_guards(g.recv), false));
        }
        if let Some(n) = const_num(e) {
            return Some((ETy::Lit(n), 0, false));
        }
        use BinaryOp::*;
        match unparen(e) {
            Expr::Ident(id) => match self.var_ty(id.sym.as_str()) {
                Ty::Dyn => None,
                t => Some((t.into(), 0, false)),
            },
            Expr::Bin(b) if matches!(b.op, Add | Sub | Mul | Div | Mod | BitAnd | BitOr | BitXor | LShift | RShift | ZeroFillRShift) => {
                let (lt, lg, _) = self.spec_walk(&b.left)?;
                let (rt, rg, _) = self.spec_walk(&b.right)?;
                let bits = !matches!(b.op, Add | Sub | Mul | Div | Mod);
                // A bitwise operator takes int32s (`typed`): an f64 operand needs a gate.
                if bits && (lt == ETy::F64 || rt == ETy::F64) {
                    return None;
                }
                match self.bin_type(b, lt, rt) {
                    ETy::Dyn => None,
                    t => Some((t, lg + rg, true)),
                }
            }
            Expr::Unary(u) if u.op == UnaryOp::Minus => match self.spec_walk(&u.arg)? {
                (ETy::Lit(n), g, f) => Some((ETy::Lit(-n), g, f)),
                (_, g, _) => Some((ETy::F64, g, true)),
            },
            Expr::Unary(u) if u.op == UnaryOp::Tilde => match self.spec_walk(&u.arg)? {
                (ETy::I32, g, _) => Some((ETy::I32, g, true)),
                _ => None,
            },
            Expr::Call(c) => {
                let t = self.gate(c)?;
                let (_, g, f) = self.spec_walk(&c.args[0].expr)?;
                Some((t.into(), g, f || g > 0))
            }
            _ => None,
        }
    }

    /// The type `e` is compiled as a region with, when it is one worth it: typed, with a guard,
    /// and more than a lone field read (which the property cache serves as fast) or a read that
    /// replaces a call or a `??`.
    pub(super) fn region_ty(&self, e: &Expr) -> Option<Ty> {
        if self.spec.is_some() || self.no_spec || self.conv_view || !self.structs.any() {
            return None;
        }
        // A gate of an element alone is one instruction (`typed::gate_call`).
        if let Expr::Call(c) = unparen(e)
            && self.gate(c).is_some()
            && matches!(unparen(&c.args[0].expr), Expr::Member(m) if matches!(m.prop, MemberProp::Computed(_)))
        {
            return None;
        }
        match self.spec_walk(e)? {
            (ETy::F64, g, true) if g > 0 => Some(Ty::F64),
            (ETy::I32, g, true) if g > 0 => Some(Ty::I32),
            _ => None,
        }
    }

    /// Whether a region whose value leaves it as a value (no gate converts it) is worth its jump
    /// over the code as written: it replaces a helper's call or a `??` (a fold), or it computes a
    /// typed operation. A lone guarded read is not (the cached property read serves it as fast).
    /// One operation was left as written once, when the interpreter ran it about as fast either
    /// way; compiled code runs it typed much faster (`new Vec3(this.x + o.x, ...)`: its reads and
    /// its sum in machine registers instead of three values written to the frame), and the
    /// interpreter runs it no slower (x64, instructions: bench/typed/vecmath.ts 5.60 -> 5.53
    /// billion interpreted, 3.85 -> 3.34 compiled; nbody 7.09 -> 7.00, 4.71 -> 4.02).
    pub(super) fn region_worth(&self, e: &Expr) -> bool {
        let (ops, folded) = self.region_ops(e);
        folded || ops >= 1
    }

    /// The typed operations of a region's tree, and whether a guard of it folds a call or a `??`.
    fn region_ops(&self, e: &Expr) -> (usize, bool) {
        if let Some(g) = self.guard_of(e) {
            return (0, g.folded);
        }
        if self.elem_of(e).is_some() {
            return (0, false);
        }
        match unparen(e) {
            Expr::Bin(b) => {
                let (l, lf) = self.region_ops(&b.left);
                let (r, rf) = self.region_ops(&b.right);
                (l + r + 1, lf || rf)
            }
            Expr::Unary(u) => {
                let (n, f) = self.region_ops(&u.arg);
                (n + 1, f)
            }
            Expr::Call(c) if self.gate(c).is_some() => self.region_ops(&c.args[0].expr),
            _ => (0, false),
        }
    }

    /// `dst = e`, a region of type `t` (`region_ty`): its typed code, every guard's miss to the
    /// code as written. `want`: `Dyn` leaves the value as it is on each path (a value); `F64` /
    /// `I32` a gate's: the typed path converts as typed code does, the miss with the gate.
    pub(super) fn region(&mut self, e: &Expr, dst: usize, want: Ty, t: Ty) -> R<()> {
        self.structs.regions += 1;
        let m = self.mark();
        self.spec = Some(Vec::new());
        // Straight into `dst` (written last, as `expr_to` writes) unless converted.
        let typed = match (want, t) {
            (Ty::F64, Ty::I32) => self.i32_reg(e, ETy::I32, None).map(|r| _ = self.emit(enc_abc(Op::WToF, dst as u32, r as u32, 0))),
            (Ty::I32, Ty::F64) => self.f64_reg(e, ETy::F64, None).map(|r| _ = self.emit(enc_abc(Op::ToI32, dst as u32, r as u32, 0))),
            _ => self.expr_to(e, dst),
        };
        let misses = self.spec.take().unwrap_or_default();
        typed?;
        let j = self.jmp();
        let here = self.here();
        self.patch_all(misses, here)?;
        self.no_spec = true;
        let written = match want {
            Ty::Dyn => self.expr_to(e, dst),
            _ => self.expr_any(e).map(|x| {
                let gate = if want == Ty::F64 { Op::ToF64 } else { Op::ToI32 };
                self.emit(enc_abc(gate, dst as u32, x as u32, 0));
            }),
        };
        self.no_spec = false;
        written?;
        let end = self.here();
        self.patch(j, end)?;
        self.release(m);
        Ok(())
    }

    /// Notes a read the bundler made of a predicted struct's field that is compiled as a property
    /// read: alone in untyped code (`TableReport::synthetic_property_reads`).
    pub(super) fn note_lone_read(&mut self, e: &Expr) {
        if !self.no_spec && !self.structs.list.is_empty() && self.guard_of(e).is_some_and(|g| g.synthetic) {
            self.structs.synthetic_lone += 1;
        }
    }

    /// The register that holds the receiver `e` in a region's typed code: a pure one's own, or a
    /// member receiver read guarded into a temporary (its miss the region's). The caller owns the
    /// mark.
    fn recv_reg(&mut self, e: &Expr) -> R<usize> {
        let Some(r) = self.member_recv(e) else { return self.expr_any(e) };
        let t = self.alloc(1, e.span())?;
        match r {
            MemberRecv::Field(o, f) | MemberRecv::Helper(o, f) => {
                let helper = matches!(self.member_recv(e), Some(MemberRecv::Helper(..)));
                let x = self.recv_reg(o)?;
                // The slot is found and proved at run time, by the instruction's own cache.
                let pos = self.field_op(Op::GetFieldV, t, x, 0, &f);
                self.spec.as_mut().expect("a member receiver in a region").push(Patch::Field(pos));
                if helper {
                    // `h(o)` is `o.f ?? o`: where `o.f` is nullish the helper's `??` decides.
                    let j = self.emit(enc_abc(Op::JmpNil, t as u32, 0, 0));
                    self.emit(0);
                    self.spec.as_mut().unwrap().push(Patch::Aux(j));
                }
            }
            MemberRecv::Elem(o, i) => {
                let x = self.recv_reg(o)?;
                let ix = self.index_reg(i)?;
                let pos = self.emit(enc_abc(Op::GetElemV, t as u32, x as u32, ix as u32));
                self.emit(0);
                self.spec.as_mut().expect("a member receiver in a region").push(Patch::Aux(pos));
            }
        }
        self.structs.member_reads += 1;
        Ok(t)
    }

    /// The register holding an index in a region's typed code: a literal loaded, a typed operation
    /// computed, a variable's own. An operation on typed numbers with no guard in it is computed
    /// with the generic instructions (`index_arith`): on numbers they run no code and give the
    /// same number, an int32 where the operands are int32s, which is what an index is. The caller
    /// owns the mark.
    fn index_reg(&mut self, i: &Expr) -> R<usize> {
        if let Some(n) = const_num(i) {
            let r = self.alloc(1, i.span())?;
            self.load_num(r, n)?;
            return Ok(r);
        }
        self.key_any(i)
    }

    /// The register holding an element's key `e` (the caller owns the mark): `expr_any`, but an
    /// index computed from typed variables and literals with `+`, `-`, `*` is computed with the
    /// generic instructions (`index_arith`): on numbers they run no code and give the same number,
    /// an int32 where it is one, where the typed instructions would widen each int32 to a double
    /// first.
    pub(super) fn key_any(&mut self, e: &Expr) -> R<usize> {
        // An int32 the typed instructions compute as one (a sum whose range is proved: `typed`)
        // needs nothing of the generic ones.
        if self.index_arith || !matches!(unparen(e), Expr::Bin(_)) || !self.plain_arith(e) || self.ety(e) == ETy::I32 {
            return self.expr_any(e);
        }
        self.index_arith = true;
        let r = self.expr_any(e);
        self.index_arith = false;
        r
    }

    /// `dst = e`, `+`, `-`, `*` of numbers (`plain_arith`), with the generic instructions: an int32
    /// where the operands are and the result fits, as JS computes it.
    pub(super) fn int_arith_to(&mut self, e: &Expr, dst: usize) -> R<()> {
        let was = core::mem::replace(&mut self.index_arith, true);
        let r = self.expr_to(e, dst);
        self.index_arith = was;
        r
    }

    /// `+`, `-`, `*` on number literals and variables that hold numbers (typed, or dynamic but
    /// always a number: `infer::Decided::numeric`), read with no code run.
    pub(super) fn plain_arith(&self, e: &Expr) -> bool {
        match unparen(e) {
            Expr::Bin(b) if matches!(b.op, BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul) => self.plain_arith(&b.left) && self.plain_arith(&b.right),
            Expr::Ident(id) => {
                let name = id.sym.as_str();
                (self.var_ty(name) != Ty::Dyn || self.find(name).is_some_and(|(l, _)| l.inf.numeric)) && !self.in_tdz(name)
            }
            Expr::Lit(Lit::Num(_)) => true,
            _ => false,
        }
    }

    /// `dst = ` the guarded read `g` (in a region: its miss joins the region's).
    pub(super) fn guard_read(&mut self, g: Guard, dst: usize) -> R<()> {
        let m = self.mark();
        let r = self.recv_reg(g.recv)?;
        let op = if g.kind == Ty::F64 { Op::GetFieldF } else { Op::GetFieldW };
        let pos = self.field_op(op, dst, r, g.slot, &g.field);
        self.spec.as_mut().expect("a guarded read in a region").push(Patch::Field(pos));
        self.structs.reads += 1;
        self.structs.folded += g.folded as usize;
        self.structs.synthetic += g.synthetic as usize;
        self.release(m);
        Ok(())
    }

    /// `dst = ` the guarded element read `g` (in a region: its miss joins the region's).
    pub(super) fn elem_read(&mut self, g: ElemGuard, dst: usize) -> R<()> {
        let m = self.mark();
        let r = self.recv_reg(g.recv)?;
        let ix = match g.index {
            Some(i) => self.index_reg(i)?,
            None => 0,
        };
        let pos = self.emit(enc_abc(g.op, dst as u32, r as u32, ix as u32));
        self.emit(0);
        self.spec.as_mut().expect("a guarded read in a region").push(Patch::Aux(pos));
        self.structs.elem_reads += 1;
        self.release(m);
        Ok(())
    }

    /// A field instruction (`interp/fields.rs`): A B C, the field's name, an empty cache, the miss
    /// (patched later). Its place.
    pub(super) fn field_op(&mut self, op: Op, a: usize, b: usize, slot: usize, field: &str) -> usize {
        let pos = self.emit(enc_abc(op, a as u32, b as u32, slot as u32));
        self.emit(intern(field));
        self.emit(0);
        self.emit(0);
        self.emit(0);
        pos
    }

    /// `p.x = e` / `p.x op= e` written to a predicted struct's field, guarded, when the value is a
    /// region of the field's kind (see the module comment). `false`: nothing compiled.
    pub(super) fn field_store(&mut self, a: &AssignExpr, op: Option<BinaryOp>, dst: Option<usize>) -> R<bool> {
        if self.spec.is_some() || self.no_spec || self.structs.list.is_empty() {
            return Ok(false);
        }
        let AssignTarget::Simple(SimpleAssignTarget::Member(mem)) = &a.left else { return Ok(false) };
        let MemberProp::Ident(f) = &mem.prop else { return Ok(false) };
        if matches!(unparen(&mem.obj), Expr::This(_)) && !self.pure_recv(&mem.obj) {
            return Ok(false);
        }
        let Some((slot, kind)) = self.field_of(&mem.obj, f.sym.as_str()) else { return Ok(false) };
        let Some((rt, guards, _)) = self.spec_walk(&a.right) else { return Ok(false) };
        let vt = match op {
            None => rt,
            Some(bop) => {
                let bits = !matches!(bop, BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod);
                if bits && (kind == Ty::F64 || rt == ETy::F64) {
                    return Ok(false);
                }
                bin_ty(bop, kind.into(), rt)
            }
        };
        // An f64 into an i32 field: converted as the field converts what is stored (`x | 0`); the
        // value of the assignment, and what a miss of the write writes, stay the f64.
        let narrow = kind == Ty::I32 && matches!(vt, ETy::F64 | ETy::Lit(_)) && !matches!(vt, ETy::Lit(n) if super::typed::int_lit(n).is_some());
        // Nothing guarded but the write: the generic write's cache (`SetPropNum`) is as fast.
        let fits = matches!((kind, vt), (Ty::F64, ETy::F64 | ETy::I32) | (Ty::I32, ETy::I32)) || narrow;
        if !fits || (op.is_none() && guards == 0) {
            return Ok(false);
        }
        let field = f.sym.to_string();
        let atom = intern(&field);
        self.structs.regions += 1;
        let m = self.mark();
        // The receiver first, once, as JS evaluates it.
        let obj = self.expr_any(&mem.obj)?;
        let v = self.alloc(1, a.span)?;
        let raw = if narrow { self.alloc(1, a.span)? } else { v };
        self.spec = Some(Vec::new());
        let typed = (|| -> R<()> {
            match op {
                None if vt == kind.into() => self.expr_to(&a.right, v)?,
                None => {
                    let r = self.f64_reg(&a.right, vt, None)?;
                    self.mov(raw, r);
                }
                Some(bop) => {
                    let t = self.alloc(1, a.span)?;
                    let read = if kind == Ty::F64 { Op::GetFieldF } else { Op::GetFieldW };
                    let pos = self.field_op(read, t, obj, slot, &field);
                    self.spec.as_mut().unwrap().push(Patch::Field(pos));
                    self.structs.reads += 1;
                    self.typed_op(bop, t, kind.into(), &a.right, rt, raw, a.span)?;
                }
            }
            Ok(())
        })();
        let misses = self.spec.take().unwrap_or_default();
        typed?;
        if narrow {
            self.emit(enc_abc(Op::ToI32, v as u32, raw as u32, 0));
        }
        let write = if kind == Ty::F64 { Op::SetFieldF } else { Op::SetFieldW };
        let set = self.field_op(write, obj, v, slot, &field);
        self.structs.writes += 1;
        if let Some(d) = dst {
            self.mov(d, raw);
        }
        let j = self.jmp();
        // A guard's miss in the value: the assignment as written.
        let here = self.here();
        self.patch_all(misses, here)?;
        self.no_spec = true;
        let written = match op {
            None => self.expr_to(&a.right, raw),
            Some(bop) => {
                self.get_prop(raw, obj, atom);
                self.binary(bop, raw, &a.right, raw, a.span)
            }
        };
        self.no_spec = false;
        written?;
        // The write's miss: the generic write of the same value.
        let here = self.here();
        self.patch(Patch::Field(set), here)?;
        self.set_prop(obj, atom, raw);
        if let Some(d) = dst {
            self.mov(d, raw);
        }
        let end = self.here();
        self.patch(j, end)?;
        self.release(m);
        Ok(true)
    }

    /// `a[i] = e` / `a[i] op= e` written to an element of a predicted dense or typed array,
    /// guarded, when the value is a region or the write an operation on the element. `false`:
    /// nothing compiled.
    pub(super) fn elem_store(&mut self, a: &AssignExpr, op: Option<BinaryOp>, dst: Option<usize>) -> R<bool> {
        if self.spec.is_some() || self.no_spec || !self.structs.any() {
            return Ok(false);
        }
        let AssignTarget::Simple(SimpleAssignTarget::Member(mem)) = &a.left else { return Ok(false) };
        let MemberProp::Computed(c) = &mem.prop else { return Ok(false) };
        // The element's kind as written, and the instructions that write it.
        let (kind, typed_array) = match self.pred_of(&mem.obj) {
            Pred::Dense(k, _) => (k, false),
            Pred::Typed(_) => (Ty::F64, true),
            _ => return Ok(false),
        };
        let Some((rt, guards, _)) = self.spec_walk(&a.right) else { return Ok(false) };
        // Nothing guarded in the value: one instruction, with no region and no miss.
        if op.is_none() && guards == 0 {
            return self.elem_store_num(mem, c, &a.right, rt, dst);
        }
        let vt = match op {
            None => rt,
            Some(bop) => {
                let bits = !matches!(bop, BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod);
                if bits && (kind == Ty::F64 || rt == ETy::F64) {
                    return Ok(false);
                }
                bin_ty(bop, kind.into(), rt)
            }
        };
        // What the write takes: a dense array a value of its kind (an `i32` into an `f64[]`
        // widens); a typed array either, converted as its element type converts.
        // An f64 into an `i32[]` is converted as the array converts what is stored (`x | 0`); the
        // value of the assignment, and what a miss of the write writes, stay the f64.
        let narrow = !typed_array && kind == Ty::I32 && (vt == ETy::F64 || matches!(vt, ETy::Lit(n) if super::typed::int_lit(n).is_none()));
        let wt = match (kind, vt, typed_array) {
            (_, ETy::Dyn, _) => return Ok(false),
            (Ty::I32, _, false) => Ty::I32,
            (_, ETy::I32, true) => Ty::I32,
            (Ty::I32, ETy::Lit(n), true) if super::typed::int_lit(n).is_some() => Ty::I32,
            _ => Ty::F64,
        };
        self.structs.regions += 1;
        let m = self.mark();
        // The receiver and the index first, once, as JS evaluates them.
        let obj = self.expr_any(&mem.obj)?;
        let ix = if matches!(unparen(&c.expr), Expr::Bin(_)) {
            self.key_any(&c.expr)?
        } else {
            let ix = self.alloc(1, a.span)?;
            self.expr_to(&c.expr, ix)?;
            ix
        };
        let v = self.alloc(1, a.span)?;
        let raw = if narrow { self.alloc(1, a.span)? } else { v };
        self.spec = Some(Vec::new());
        let typed = (|| -> R<()> {
            let value = |c: &mut Self, e: &Expr, t: ETy, dst: usize| -> R<()> {
                if wt == Ty::F64 || narrow {
                    let r = c.f64_reg(e, t, None)?;
                    c.mov(dst, r);
                } else {
                    let r = c.i32_reg(e, t, None)?;
                    c.mov(dst, r);
                }
                Ok(())
            };
            match op {
                None => value(self, &a.right, vt, raw)?,
                Some(bop) => {
                    let t = self.alloc(1, a.span)?;
                    let read = match (typed_array, kind) {
                        (false, Ty::I32) => Op::GetElemW,
                        (false, _) => Op::GetElemF,
                        (true, Ty::I32) => Op::GetTypedW,
                        (true, _) => Op::GetTypedF,
                    };
                    let pos = self.emit(enc_abc(read, t as u32, obj as u32, ix as u32));
                    self.emit(0);
                    self.spec.as_mut().unwrap().push(Patch::Aux(pos));
                    self.structs.elem_reads += 1;
                    let r = self.alloc(1, a.span)?;
                    self.typed_op(bop, t, kind.into(), &a.right, rt, r, a.span)?;
                    // The result of the operation is `vt`; as the write takes it.
                    if wt == Ty::F64 && vt == ETy::I32 {
                        self.emit(enc_abc(Op::WToF, v as u32, r as u32, 0));
                    } else {
                        self.mov(raw, r);
                    }
                }
            }
            Ok(())
        })();
        let misses = self.spec.take().unwrap_or_default();
        typed?;
        if narrow {
            self.emit(enc_abc(Op::ToI32, v as u32, raw as u32, 0));
        }
        let write = match (typed_array, wt) {
            (false, Ty::I32) => Op::SetElemW,
            (false, _) => Op::SetElemF,
            (true, Ty::I32) => Op::SetTypedW,
            (true, _) => Op::SetTypedF,
        };
        let set = self.emit(enc_abc(write, obj as u32, ix as u32, v as u32));
        self.emit(0);
        self.structs.elem_writes += 1;
        if let Some(d) = dst {
            self.mov(d, raw);
        }
        let j = self.jmp();
        // A guard's miss in the value: the assignment as written.
        let here = self.here();
        self.patch_all(misses, here)?;
        self.no_spec = true;
        let written = match op {
            None => self.expr_to(&a.right, raw),
            Some(bop) => {
                self.emit(enc_abc(Op::GetElem, raw as u32, obj as u32, ix as u32));
                self.binary(bop, raw, &a.right, raw, a.span)
            }
        };
        self.no_spec = false;
        written?;
        // The write's miss: the generic write of the same value.
        let here = self.here();
        self.patch(Patch::Aux(set), here)?;
        self.emit(enc_abc(Op::SetElem, obj as u32, ix as u32, raw as u32));
        if let Some(d) = dst {
            self.mov(d, raw);
        }
        let end = self.here();
        self.patch(j, end)?;
        self.release(m);
        Ok(true)
    }

    /// `a[i] = e` where `e` is typed with nothing guarded in it (a typed local, a literal,
    /// arithmetic on them) and `a` a predicted dense or typed array: `e` computed typed and
    /// written by one instruction, `SetNumF` / `SetNumW` (`interp/elements.rs`), whose slow path is
    /// the generic write of the same value, so neither a region nor a miss: an `f64` into an
    /// `i32[]` is converted as the array converts what is stored, the assignment's value stays the
    /// `f64`. The receiver and the index first, once, as JS evaluates them. `false`: nothing
    /// compiled (the value is dynamic).
    fn elem_store_num(&mut self, mem: &MemberExpr, c: &ComputedPropName, value: &Expr, vt: ETy, dst: Option<usize>) -> R<bool> {
        let int = match vt {
            ETy::I32 => true,
            ETy::Lit(n) => super::typed::int_lit(n).is_some(),
            ETy::F64 => false,
            ETy::Dyn => return Ok(false),
        };
        let m = self.mark();
        let obj = self.expr_any(&mem.obj)?;
        // The value assigns nothing (a typed tree): a variable's own register is the index.
        let ix = self.key_any(&c.expr)?;
        let v = if int { self.i32_reg(value, vt, None)? } else { self.f64_reg(value, vt, None)? };
        self.emit(enc_abc(if int { Op::SetNumW } else { Op::SetNumF }, obj as u32, ix as u32, v as u32));
        self.structs.elem_writes += 1;
        if let Some(d) = dst {
            self.mov(d, v);
        }
        self.release(m);
        Ok(true)
    }

    // -----------------------------------------------------------------------------------------
    // Dense stores

    /// The kind the binding `name` (seen from here) makes the arrays stored into it: a variable
    /// declared `f64[]` / `i32[]`.
    pub(super) fn dense_var(&self, name: &str) -> Option<Ty> {
        match self.find(name)?.0.pred {
            Pred::Dense(k, true) => Some(k),
            _ => None,
        }
    }

    /// The kind the property `f` of what `obj` is predicted to be makes the arrays stored into it:
    /// a class's field declared `f64[]` / `i32[]`.
    pub(super) fn dense_member(&self, obj: &Expr, f: &str) -> Option<Ty> {
        let p = match self.pred_of(obj) {
            Pred::Obj(i) => self.structs.objs[i].fields.iter().find(|(n, _)| n == f)?.1,
            Pred::Inst(s) => *self.structs.list[s].refs.get(f)?,
            _ => return None,
        };
        match p {
            Pred::Dense(k, _) => Some(k),
            _ => None,
        }
    }

    /// The kind the function being compiled makes the arrays it returns: a result declared
    /// `f64[]` / `i32[]`.
    pub(super) fn dense_result(&self) -> Option<Ty> {
        let f = self.fns.last()?;
        if f.synthetic || f.is_main() {
            return None;
        }
        match self.structs.results.get(&f.span.lo)? {
            Pred::Dense(k, _) => Some(*k),
            _ => None,
        }
    }

    /// `ToDense r k`: the array in R[r] made dense of kind `k`, in place (`kind`: none, nothing).
    pub(super) fn dense_store(&mut self, r: usize, kind: Option<Ty>) {
        if let Some(k) = kind {
            self.emit(enc_abc(Op::ToDense, r as u32, (k == Ty::I32) as u32, 0));
            self.structs.dense_stores += 1;
        }
    }

    // -----------------------------------------------------------------------------------------
    // The rules

    /// Whether the rules of what is not the class itself are looked for (`delete`, a prototype's
    /// member assigned, a class extended): in a module as written, not in a bundler's tree.
    fn rules_checked(&self) -> bool {
        self.table.mode != Mode::Lenient
    }

    /// The struct class `c` (`s`) holds the rules; else each break of them is noted (blaming the
    /// class's entry) and the class is compiled as an ordinary one.
    pub(super) fn struct_rules(&mut self, c: &Class, s: usize) -> R<bool> {
        let pos = self.structs.list[s].pos;
        let blame = vec![pos];
        let mut ok = true;
        if let Some(h) = &c.super_class {
            self.type_note(h.span(), "a struct class cannot extend another class", blame.clone())?;
            ok = false;
        }
        let declared: Vec<(String, Option<Ty>)> = self.structs.list[s].fields.clone();
        for (name, kind, span) in written_fields(c) {
            let Some(name) = name else {
                self.type_note(span, "a struct's field has a plain name", blame.clone())?;
                ok = false;
                continue;
            };
            if name == "__proto__" {
                self.type_note(span, "a struct's field cannot be named `__proto__`", blame.clone())?;
                ok = false;
                continue;
            }
            // A bundler's table gives the kinds (the tree has no annotations left).
            let kind = declared.iter().find(|(n, _)| *n == name).and_then(|(_, k)| *k).or((kind != Ty::Dyn).then_some(kind));
            if kind.is_none() {
                self.type_note(span, &format!("the field `{name}` of a struct class is declared f64 or i32"), blame.clone())?;
                ok = false;
            }
        }
        let names: HashSet<&str> = declared.iter().map(|(n, _)| n.as_str()).collect();
        if names.len() != declared.len() {
            self.type_note(c.span, "a struct class declares each field once", blame.clone())?;
            ok = false;
        }
        if declared.len() > tsundere_core::structs::MAX_FIELDS {
            let msg = format!("a struct class has at most {} fields", tsundere_core::structs::MAX_FIELDS);
            self.type_note(c.span, &msg, blame.clone())?;
            ok = false;
        }
        if declared.is_empty() || declared.iter().any(|(_, k)| k.is_none()) {
            ok = false;
        }
        if ok {
            self.structs.compiled += 1;
            // Taken from a bundler's table: an error no entry is blamed for drops it with the rest.
            if self.table.mode == Mode::Lenient {
                self.table.used.insert(pos);
            }
        }
        Ok(ok)
    }

    /// What a declaration says `e` is an instance of (not an inference): what the rules hold the
    /// program to.
    fn declared_inst(&self, e: &Expr) -> Option<usize> {
        match unparen(e) {
            Expr::Ident(id) => match self.find(id.sym.as_str()).map(|(l, _)| l.pred) {
                Some(Pred::Inst(s)) => Some(s),
                _ => None,
            },
            e => match self.pred_of(e) {
                Pred::Inst(s) => Some(s),
                _ => None,
            },
        }
    }

    /// `class D extends C` where `C` is a struct class.
    pub(super) fn check_extends(&mut self, heritage: &Expr) -> R<()> {
        if self.rules_checked() && matches!(self.pred_of(heritage), Pred::Class(_)) {
            self.type_note(heritage.span(), "a struct class cannot be extended", Vec::new())?;
        }
        Ok(())
    }

    /// `delete p.x` of a field of a predicted struct; `delete a[i]` of a variable declared
    /// `f64[]` / `i32[]`.
    pub(super) fn check_delete(&mut self, target: &Expr) -> R<()> {
        if !self.rules_checked() {
            return Ok(());
        }
        if let Expr::Member(m) = unparen(target)
            && let MemberProp::Ident(f) = &m.prop
            && let Some(s) = self.declared_inst(&m.obj)
            && self.structs.list[s].fields.iter().any(|(n, k)| n == f.sym.as_str() && k.is_some())
        {
            self.type_note(m.span, "a struct's field cannot be deleted", Vec::new())?;
        }
        if let Expr::Member(m) = unparen(target)
            && let MemberProp::Computed(_) = &m.prop
            && let Expr::Ident(id) = unparen(&m.obj)
            && self.dense_var(id.sym.as_str()).is_some()
        {
            self.type_note(m.span, "an element of a dense array cannot be deleted: it has no holes", Vec::new())?;
        }
        Ok(())
    }

    /// An assignment to `C.prototype.m` (or `C.prototype[k]`) where `C` is a struct class.
    pub(super) fn check_proto_write(&mut self, target: &AssignTarget) -> R<()> {
        if !self.rules_checked() {
            return Ok(());
        }
        if let AssignTarget::Simple(SimpleAssignTarget::Member(m)) = target
            && let Expr::Member(p) = unparen(&m.obj)
            && matches!(&p.prop, MemberProp::Ident(id) if id.sym == "prototype")
            && matches!(self.pred_of(&p.obj), Pred::Class(_))
        {
            self.type_note(m.span, "a struct class's prototype is closed: its methods cannot be replaced or added", Vec::new())?;
        }
        Ok(())
    }

    /// The writes that make a hole in a variable declared `f64[]` / `i32[]` where the module shows
    /// them: `a[a.length + k] = e` with a positive literal `k`, and `a.length = n` past the length
    /// of the literal it was made with (`made`: that length, when the variable is a `const` made
    /// from a literal and nothing else changes its length).
    pub(super) fn check_dense_write(&mut self, target: &AssignTarget) -> R<()> {
        if !self.rules_checked() {
            return Ok(());
        }
        let AssignTarget::Simple(SimpleAssignTarget::Member(m)) = target else { return Ok(()) };
        let Expr::Ident(id) = unparen(&m.obj) else { return Ok(()) };
        let name = id.sym.as_str();
        if self.dense_var(name).is_none() {
            return Ok(());
        }
        match &m.prop {
            MemberProp::Computed(c) => {
                if let Expr::Bin(b) = unparen(&c.expr)
                    && b.op == BinaryOp::Add
                    && is_length_of(&b.left, name)
                    && const_num(&b.right).is_some_and(|k| k >= 1.0)
                {
                    self.type_note(m.span, "a write past the end of a dense array makes a hole: it has none", Vec::new())?;
                }
            }
            MemberProp::Ident(f) if f.sym == "length" => {
                if self.structs.short_lengths.contains(&m.span.lo) {
                    self.type_note(m.span, "a longer length makes holes in a dense array: it has none", Vec::new())?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// The literal of a place declared `f64[]` / `i32[]`: an element that is no number (a string,
    /// a boolean, `null`, an object or array literal) or a hole is an error.
    pub(super) fn check_dense_literal(&mut self, e: &Expr) -> R<()> {
        if !self.rules_checked() {
            return Ok(());
        }
        let Expr::Array(a) = unparen(e) else { return Ok(()) };
        for el in &a.elems {
            match el {
                None => {
                    self.type_note(a.span, "a dense array's literal has a hole: write a number there", Vec::new())?;
                }
                Some(ExprOrSpread { spread: None, expr }) if !number_like(expr) => {
                    self.type_note(expr.span(), "a dense array's element is a number: this is not one", Vec::new())?;
                }
                _ => {}
            }
        }
        Ok(())
    }
}

/// The `a.length = n` that make holes where the module shows it (see `check_dense_write`): `a` a
/// variable declared `f64[]` / `i32[]`, once in the module, with a literal of fewer elements than
/// the literal `n` (an array literal, `new Array(k)`), and used nowhere but in element and
/// `length` reads and in those assignments, so nothing else changes its length.
fn short_lengths(stmts: &[Stmt], bindings: &HashMap<BytePos, Pred>) -> HashSet<BytePos> {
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
fn is_length_of(e: &Expr, name: &str) -> bool {
    matches!(unparen(e), Expr::Member(m) if matches!(unparen(&m.obj), Expr::Ident(id) if id.sym == name) && matches!(&m.prop, MemberProp::Ident(f) if f.sym == "length"))
}

/// An element of a literal that can be a number: anything but a literal that is not one.
fn number_like(e: &Expr) -> bool {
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
fn inert(s: &Stmt) -> bool {
    match s {
        Stmt::Empty(_) => true,
        Stmt::Decl(Decl::Fn(_)) => true,
        Stmt::Decl(Decl::Class(c)) => inert_class(&c.class),
        Stmt::Decl(Decl::Var(v)) => v.decls.iter().all(|d| matches!(d.name, Pat::Ident(_)) && d.init.as_deref().is_none_or(inert_expr)),
        _ => false,
    }
}

fn inert_class(c: &Class) -> bool {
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
fn inert_expr(e: &Expr) -> bool {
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
fn helpers(stmts: &[Stmt]) -> HashMap<String, Helper> {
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
        out.retain(|name, _| !stmts.iter().any(|s| super::infer::writes_binding(s, name)));
    }
    out
}

/// The expression a body of one `return e` returns.
fn returned(stmts: &[Stmt]) -> Option<&Expr> {
    match stmts {
        [Stmt::Return(ReturnStmt { arg: Some(e), .. })] => Some(e),
        _ => None,
    }
}
