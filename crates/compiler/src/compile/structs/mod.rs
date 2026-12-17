//! The predictions of what a value is, and the typed code made from them: a class's typed fields
//! and an object type's typed properties (docs/language.md, "Typed fields": a field declared
//! `f64` / `i32` whose slot holds a number of its kind while the instance keeps its class's
//! layout, `tsundere_core::structs`), the properties declared numbers (docs/language.md, "Number
//! hints"), and an array of the dense kind `f64` / `i32`, which holds numbers of that kind only,
//! with no hole (docs/language.md, "Dense arrays"; `tsundere_core::dense`). This module owns what
//! the compiler knows of them and the code it makes from that:
//!
//! (In files: this one has the predictions and the guards a read is; `prepare.rs` what a compile
//! knows before it starts, `regions.rs` the regions and their guarded reads, `stores.rs` the guarded
//! writes and the dense stores, `rules.rs` the rules a strict compile reports.)
//!
//! - **The classes** (`Structs::objs`, `class_obj`): each class of the module whose fields are
//!   declared with hints or types, by the table (`TypeTable::field_hints`, `field_types`) or by
//!   the module's own annotations (`x: f64 = 0`, `pos: Vec3`), with its typed fields and those of
//!   the classes it extends that the module declares (`ObjInfo::typed`, `Structs::field_kinds`:
//!   the kinds `class.rs` gives its layout, `Proto::layout_fields`) and its instance methods (for
//!   the predictions of their results). A class that says `implements Struct` is an ordinary
//!   class: `Struct` is an interface's name.
//! - **The predictions** (`Pred`): where the program says a value is probably an instance of such
//!   a class: a variable or a parameter declared with the class, or with a union that has it as a
//!   member, a `let` / `const` initialised with such a value, `new C(...)`, `this` in the class's
//!   own methods, the result of a function or a method declared to return the class. The same
//!   places declared with another hint (`table::Hint`) predict it: a dense array (`f64[]`, `i32[]`,
//!   `Array<f64>`), a typed array (`Float32Array` ...), an array of a class's instances (`Vec3[]`,
//!   whose element is predicted the class), an object of an annotated type (whose property is then
//!   predicted: a member receiver, `this.vel` of `this.vel.x`). A prediction is a hint and never a
//!   type: a program where TypeScript lied computes what it computes untyped.
//! - **Guarded reads** (`guard_of`): `p.x` (a typed field of the predicted class, `p` a receiver
//!   that can be read again: `this` or a variable, or a member receiver), `p.x ?? e` (a typed
//!   field is a number, so `e` never runs where the guard holds) and `h(p)` where `h` is a
//!   module-level helper `(p) => p.x ?? e` (`helpers`): one instruction, `GetFieldF` /
//!   `GetFieldW`, that reads the slot when the receiver's shape has that typed field (the slot
//!   proved at run time), and jumps to its miss otherwise. An element of a predicted dense or
//!   typed array, `a[i]` (`elem_of`: `GetElemF` / `GetElemW`, `GetTypedF` / `GetTypedW`), with an
//!   index that is a literal, typed or a variable, and a dense array's `a.length` (`GetLenW`) are
//!   the same kind of leaf.
//! - **Member receivers** (`member_recv`): the receiver of a guarded read may itself be read: a
//!   predicted object's property (`GetFieldV`, an own data property in an inline slot), an element
//!   of an array of a class's instances (`GetElemV`), a field helper's call on a predicted object
//!   whose field is predicted (`arr(m)`: `GetFieldV`, then a miss where it is nullish, which the
//!   helper's `??` would see). Each misses where the program's code could run (an accessor, a
//!   proxy, a hole), so a region still runs no code before its last guard, and a getter on the
//!   path runs in the code as written, once.
//! - **Regions** (`region`): a tree of typed operations whose leaves are guarded reads, literals
//!   and typed variables (`spec_walk`; a pure `Math` call is an operation, `spec_math`: `MathNF`,
//!   its miss a guard's), compiled once typed (the unchecked instructions of the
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
//! - **Literal layouts** (`LiteralPlace`, `rules::literal_layout`): an object literal that is the
//!   value of a place predicted an object of a type whose properties are declared `f64` / `i32`
//!   (`ObjInfo::kinds`: a binding, a function's result, an instance field, a parameter of the
//!   module's function it is passed to, a property of such a literal, an element of an array literal
//!   of a place declared an array of the type: `Placed::Array`) is made in the type's typed
//!   layout (`objects::object_lit_in`; docs/objects.md, "Literal layouts"), and the type's typed
//!   properties are read and written as a class's typed fields wherever the type predicts them.
//!
//! The rules, errors at their place in a module as written (a strict compile, `check`), which a
//! lenient compile (`compile_tree`) does not look for: a typed field has an initialiser and is not
//! optional (`rules::typed_field_rules`; a bundler's tree leaves such a field a hint). A dense
//! array has no hole: `delete a[i]`, `a[a.length + k] = e` (`k` a positive literal) and `a.length
//! = n` past the length of the literal it was made with are errors where `a` is declared so, and
//! so is a literal of such a place with an element that is no number or a hole. What is not
//! visible fails at run time (`tsundere_core::dense`).

use std::collections::{HashMap, HashSet};

use swc_common::{BytePos, Span, Spanned};
use swc_ecma_ast::*;
use swc_ecma_visit::{Visit, VisitWith};
use tsundere_core::build::intern;
use tsundere_core::opcode::{Op, enc_abc};

use super::expr::{const_num, unparen};
use super::scope::{Binding, Kind};
use super::table::{Hint, Mode, NumType, TargetKind, TypedArray};
use super::typed::{ETy, Ty, ann_ty, bin_ty};
use super::{Compiler, Patch, R};

pub(super) mod prepare;
mod regions;
mod rules;
mod stores;

use self::prepare::*;

/// What a binding or an expression is predicted to hold (see the module comment).
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(super) enum Pred {
    #[default]
    None,
    /// A function whose result is predicted `Structs::results` at its node's place.
    Returns(BytePos),
    /// A dense array of numbers of the kind (`F64` / `I32`); `true`: a variable declared so,
    /// whose stores make the array dense (`dense_store`).
    Dense(Ty, bool),
    /// An array whose elements are `Obj(i)`: instances of a class (`Vec3[]`), objects of an object
    /// type (`Finger[]`).
    ObjElems(usize),
    /// A typed array of the element type.
    Typed(TypedArray),
    /// An array of any elements (`Hint::Array`): only its `length` is read by it.
    Array,
    /// A string (`Hint::String`): its `length`, and `charCodeAt`'s result a number.
    Str,
    /// An object whose properties are predicted `Structs::objs[i]`.
    Obj(usize),
    /// A class whose instances are `Obj(i)` (its constructor).
    ObjClass(usize),
    /// A number by its declaration (`Hint::Number`: a variable, a parameter or a result declared
    /// `number`): read as one in a converting tree (`convert::num_read`). No type: the place
    /// holds any value.
    Num,
}

/// An object whose properties are predicted: an instance of a class with fields declared with
/// hints or types (the typed fields of the classes it extends that the module declares too), or
/// an object of an annotated type.
pub(super) struct ObjInfo {
    fields: Vec<(String, Pred)>,
    /// The properties declared numbers (`Hint::Number`, `Hint::Typed`): read as numbers in a
    /// converting tree (`convert::num_prop`).
    pub(super) nums: HashSet<String>,
    /// A class's instance methods and getters (their results' predictions), its own and those of
    /// the classes it extends that the module declares.
    pub(super) methods: HashMap<String, BytePos>,
    pub(super) getters: HashMap<String, BytePos>,
    /// A class's static methods declared to return a number type (the class's own and those of
    /// the classes it extends): a call on the class itself reads its result as a number
    /// (`convert::method_of`).
    pub(super) statics: HashMap<String, BytePos>,
    /// A class's typed fields (docs/language.md, "Typed fields"): each one's name, the slot the
    /// compile guesses it is in (its instruction proves the slot at run time) and its kind. An
    /// object type's properties declared `f64` / `i32` (`Hint::Typed`) alike, by their order in the
    /// type (a literal of the type has its own).
    pub(super) typed: Vec<(String, usize, Ty)>,
    /// An object type's properties declared `f64` / `i32` and not optional (`Hint::Typed`), in its
    /// order: the kinds an object literal made for a place of the type gives their slots
    /// (docs/objects.md, "Literal layouts"; `objects::object_lit_in`). None for a class.
    pub(super) kinds: Vec<(String, Ty)>,
    /// A class's layout (docs/objects.md, "Class layouts"), as the compile guesses it: every
    /// field its instances have from their `new`, of any kind, with the slot it is guessed in and
    /// its kind; those of the classes it extends that the module declares first. A read or a
    /// write of one of these names off a predicted instance is a declared field's (`decl_field`).
    /// None for an object type, whose literals have their keys in their own orders.
    pub(super) layout: Vec<(String, usize, Ty)>,
}

/// The place an object literal is the value of, when the place is declared with an object type
/// whose properties declared `f64` / `i32` make a typed layout (docs/objects.md, "Literal
/// layouts"): the place's predicted object (`ObjInfo::kinds`), and its type as written (a module as
/// written; none in a bundler's tree), which the rules read (`rules::literal_layout`). Also the
/// place of the elements of an array literal that is the value of a place declared `T[]` (`Placed::Array`).
#[derive(Clone)]
pub(super) struct LiteralPlace {
    pub(super) obj: usize,
    pub(super) ty: Option<TsType>,
}

/// A literal that is the value of a typed place (`literal_place`): an object literal made in the
/// place's type's layout, or an array literal of a place declared `T[]` whose elements that are
/// object literals are made in `T`'s (the place is the elements').
#[derive(Clone, Copy)]
pub(in crate::compile) enum Placed<'e> {
    Object(&'e ObjectLit),
    Array(&'e ArrayLit),
}

impl Placed<'_> {
    pub(in crate::compile) fn span(&self) -> Span {
        match self {
            Placed::Object(o) => o.span,
            Placed::Array(a) => a.span,
        }
    }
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

/// What a compile knows of the module's classes and predictions.
#[derive(Default)]
pub(super) struct Structs {
    /// The objects whose properties are predicted (`Pred::Obj`).
    pub(super) objs: Vec<ObjInfo>,
    /// The declared number type of each method's result (`f64` / `i32`), by where its function
    /// starts: a converting tree reads a call of it as a number (`convert::numeric_call`).
    pub(super) method_results: HashMap<BytePos, Ty>,
    /// Each class with fields declared with hints or types, by where its node starts: its `objs`
    /// entry.
    pub(super) class_obj: HashMap<BytePos, usize>,
    /// Each class's typed fields that keep their contract (`prepare::typed_contracts`), by where
    /// its node starts: the kinds its layout gives them (`Proto::layout_fields`).
    pub(super) field_kinds: HashMap<BytePos, Vec<(String, Ty)>>,
    /// Some predicted object has a typed field (`ObjInfo::typed`).
    pub(super) typed_fields: bool,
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
    pub(super) hinted: HashSet<BytePos>,
    pub(super) reads: usize,
    pub(super) writes: usize,
    pub(super) folded: usize,
    pub(super) synthetic: usize,
    /// The reads a bundler made of a predicted typed field that stay property reads (alone in
    /// untyped code: no region forms, and the property cache serves them as fast).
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
    /// The module makes a typed array by its class's name (`new Float32Array(n)`): a variable that
    /// starts with one is predicted one (`pred_of`), with no declaration.
    pub(super) typed_news: bool,
    /// The module-level bindings the module's code writes (`infer::module_writes`): a `let` not
    /// among them is a constant (a minifier makes a module's `const` a `let`).
    pub(super) module_written: Option<HashSet<String>>,
    /// The module's type aliases and interfaces, and the results it declares with an object type
    /// by where their functions start (a module as written): what the rules of an object literal
    /// made in a typed layout read of its type (`rules::literal_rules`).
    types: TypeNames,
    result_types: HashMap<BytePos, TsType>,
    /// The module's functions whose parameters' places a literal passed to them may be made for,
    /// by name (`prepare::arg_places`; only when some object type has typed properties).
    arg_places: HashMap<String, Vec<Option<(BytePos, Option<TsType>)>>>,
}

impl Structs {
    /// The fields of the class at `pos` declared `f64[]` / `i32[]`, with their kinds.
    pub(super) fn dense_fields(&self, pos: BytePos) -> Vec<(String, Ty)> {
        let dense = |p: &Pred| match p {
            Pred::Dense(k, _) => Some(*k),
            _ => None,
        };
        match self.class_obj.get(&pos) {
            Some(i) => self.objs[*i].fields.iter().filter_map(|(n, p)| Some((n.clone(), dense(p)?))).collect(),
            None => Vec::new(),
        }
    }

    /// Whether the compile predicts anything at all: else no region is looked for.
    fn any(&self) -> bool {
        !self.bindings.is_empty() || !self.results.is_empty() || !self.objs.is_empty() || self.typed_news
    }

    /// The prediction a hint makes in this compile (a class the compile does not predict, an object
    /// type with nothing predicted, predict nothing).
    fn pred_of_hint(&mut self, h: &Hint) -> Pred {
        match h {
            Hint::Class(p) => self.class_obj.get(p).map_or(Pred::None, |i| Pred::Obj(*i)),
            Hint::Object(props) => {
                let nums: HashSet<String> = props.iter().filter(|(_, h)| matches!(h, Hint::Number | Hint::Typed(_))).map(|(n, _)| n.clone()).collect();
                let fields: Vec<(String, Pred)> = props.iter().map(|(n, h)| (n.clone(), self.pred_of_hint(h))).filter(|(_, p)| !matches!(p, Pred::None | Pred::Num)).collect();
                if fields.is_empty() && nums.is_empty() {
                    return Pred::None;
                }
                // A property declared `f64` / `i32` keeps its contract in a literal made in the
                // type's layout: a typed field there, read and written as a class's is (a read
                // proves its slot at run time), and a number's read anywhere else.
                let kinds: Vec<(String, Ty)> = props
                    .iter()
                    .filter_map(|(n, h)| match h {
                        Hint::Typed(k) => Some((n.clone(), k.ty())),
                        _ => None,
                    })
                    .collect();
                let typed = props.iter().enumerate().filter_map(|(slot, (n, h))| if let Hint::Typed(k) = h { Some((n.clone(), slot, k.ty())) } else { None }).collect();
                self.typed_fields |= !kinds.is_empty();
                self.objs.push(ObjInfo { fields, nums, methods: HashMap::new(), getters: HashMap::new(), statics: HashMap::new(), typed, kinds, layout: Vec::new() });
                Pred::Obj(self.objs.len() - 1)
            }
            Hint::DenseArray(k) => Pred::Dense(k.ty(), false),
            Hint::ClassArray(p) => self.class_obj.get(p).map_or(Pred::Array, |i| Pred::ObjElems(*i)),
            Hint::ObjectArray(props) => match self.pred_of_hint(&Hint::Object(props.clone())) {
                Pred::Obj(i) => Pred::ObjElems(i),
                _ => Pred::Array,
            },
            Hint::TypedArray(t) => Pred::Typed(*t),
            Hint::Array => Pred::Array,
            Hint::String => Pred::Str,
            // A property's is kept by name (`ObjInfo::nums`, `ObjInfo::kinds`).
            Hint::Number | Hint::Typed(_) => Pred::Num,
        }
    }
}

/// `TSUN_GUARDED=0`: a declared field's read and write stay the generic property instructions
/// (`decl_field`; a comparison). Read once.
fn guarded_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("TSUN_GUARDED").as_deref() != Ok("0"))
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

impl Compiler {
    /// What `this` is predicted to be in the instance methods of the class `c`: an instance of it
    /// (a class with fields declared with hints or types).
    pub(super) fn this_pred(&self, c: &Class) -> Pred {
        self.structs.class_obj.get(&c.span.lo).map_or(Pred::None, |i| Pred::Obj(*i))
    }

    /// What the class `c`'s binding is predicted to be: a class whose instances' fields are
    /// predicted.
    pub(super) fn class_pred(&self, c: &Class) -> Pred {
        self.structs.class_obj.get(&c.span.lo).map_or(Pred::None, |i| Pred::ObjClass(*i))
    }

    /// The prediction of a binding (by where its name starts) or of a function's result (by where
    /// its node starts), noted as taken.
    pub(super) fn predicted(&mut self, at: BytePos, result: bool) -> Pred {
        let map = if result { &self.structs.results } else { &self.structs.bindings };
        let Some(p) = map.get(&at).copied() else { return Pred::None };
        if self.structs.from_hints.contains(&at) {
            self.structs.hinted.insert(at);
        }
        p
    }

    /// Notes that the tree has the function whose result is predicted at `at` (a method, a function
    /// expression: `pred_of` reads theirs).
    pub(super) fn note_result(&mut self, at: BytePos) {
        if self.structs.results.contains_key(&at) && self.structs.from_hints.contains(&at) {
            self.structs.hinted.insert(at);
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
        match unparen(e) {
            Expr::This(_) => self.this_fn().class.as_ref().map_or(Pred::None, |c| c.this_pred),
            Expr::Ident(id) => self.find(id.sym.as_str()).map_or(Pred::None, |(l, _)| l.pred),
            Expr::Class(c) => self.class_pred(&c.class),
            Expr::New(n) => match self.pred_of(&n.callee) {
                Pred::ObjClass(i) => Pred::Obj(i),
                // `new Float32Array(n)`, the name the realm's (no binding of the program's): what
                // a variable that starts with it holds, as if it were declared `Float32Array`. A
                // prediction, as a declaration is: the guards test the value.
                _ => match unparen(&n.callee) {
                    Expr::Ident(id) if self.find(id.sym.as_str()).is_none_or(|(l, _)| l.kind == Kind::Global) => TypedArray::of_name(id.sym.as_str()).map_or(Pred::None, Pred::Typed),
                    _ => Pred::None,
                },
            },
            // A string's `length` is read as a string's; an array literal's as an array's.
            Expr::Lit(Lit::Str(_)) | Expr::Tpl(_) => Pred::Str,
            Expr::Array(_) => Pred::Array,
            Expr::Member(m) => match (self.pred_of(&m.obj), &m.prop) {
                // A field's hint, else a getter's result: the class's getter of the name, or the
                // one a bundler names (`TypeTable::targets`).
                (Pred::Obj(i), MemberProp::Ident(f)) => match self.obj_field(i, f.sym.as_str()) {
                    Pred::None => match self.structs.objs[i].getters.get(f.sym.as_str()) {
                        Some(at) => self.result_pred(*at),
                        None => self.target_pred(f, TargetKind::Getter),
                    },
                    p => p,
                },
                (Pred::ObjElems(i), MemberProp::Computed(_)) => Pred::Obj(i),
                (_, MemberProp::Ident(f)) => self.target_pred(f, TargetKind::Getter),
                _ => Pred::None,
            },
            Expr::Call(c) => match &c.callee {
                Callee::Expr(f) => match unparen(f) {
                    Expr::Member(m) => {
                        let MemberProp::Ident(name) = &m.prop else { return Pred::None };
                        match self.pred_of(&m.obj) {
                            Pred::Obj(i) if let Some(at) = self.structs.objs[i].methods.get(name.sym.as_str()) => self.result_pred(*at),
                            _ => self.target_pred(name, TargetKind::Method),
                        }
                    }
                    // A field helper's call on an object whose field is predicted.
                    Expr::Ident(h) if c.args.len() == 1 && c.args[0].spread.is_none() && self.helper_call(h.sym.as_str()).is_some() => {
                        let field = self.helper_call(h.sym.as_str()).unwrap();
                        match self.pred_of(&c.args[0].expr) {
                            Pred::Obj(i) => self.obj_field(i, &field),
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
            _ => Pred::None,
        }
    }

    /// The prediction of the result of the function whose node starts at `at` (a method, a getter).
    fn result_pred(&self, at: BytePos) -> Pred {
        self.structs.results.get(&at).copied().map(|p| if let Pred::Dense(k, _) = p { Pred::Dense(k, false) } else { p }).unwrap_or_default()
    }

    /// The prediction of the result of the function a bundler names as the target of the member
    /// whose name is `name` (`TypeTable::targets`: a getter a read runs, a method a call calls),
    /// when it is of `kind`. A hint, as every prediction is.
    fn target_pred(&self, name: &IdentName, kind: TargetKind) -> Pred {
        if name.span.lo.is_dummy() {
            return Pred::None;
        }
        match self.table.types().targets.get(&name.span.lo) {
            Some(t) if t.kind == kind => self.result_pred(t.func),
            _ => Pred::None,
        }
    }

    /// The typed place `e` is the value of (see `LiteralPlace`), given the place's prediction and
    /// its type as written: when `e` is an object literal (in parentheses, `as` and the like) and
    /// the place's object type declares a property `f64` / `i32`; or an array literal without a
    /// spread and the place is declared an array of such a type (`Finger[]`), whose elements are
    /// then the places of its object literals.
    pub(super) fn literal_place<'e>(&self, e: &'e Expr, pred: Pred, ty: Option<&TsType>) -> Option<(Placed<'e>, LiteralPlace)> {
        match (unparen(e), pred) {
            (Expr::Object(o), Pred::Obj(i)) if !self.structs.objs[i].kinds.is_empty() => Some((Placed::Object(o), LiteralPlace { obj: i, ty: ty.cloned() })),
            (Expr::Array(a), Pred::ObjElems(i)) if !self.structs.objs[i].kinds.is_empty() && a.elems.iter().flatten().all(|el| el.spread.is_none()) => {
                Some((Placed::Array(a), LiteralPlace { obj: i, ty: ty.and_then(|t| self.structs.types.element(t, 0)) }))
            }
            _ => None,
        }
    }

    /// The typed place `e` is the value of as the initialiser of the binding `name` just declared
    /// (`const p: P = { ... }`), whose annotation is `ann`.
    pub(in crate::compile) fn binding_literal<'e>(&self, name: &str, e: &'e Expr, ann: Option<&TsTypeAnn>) -> Option<(Placed<'e>, LiteralPlace)> {
        let pred = self.find(name).map_or(Pred::None, |(l, _)| l.pred);
        self.literal_place(e, pred, ann.map(|t| &*t.type_ann))
    }

    /// The typed place `e` is the value of as what the function being compiled returns (`return {
    /// ... }` in a function declared to return `P`).
    pub(in crate::compile) fn result_literal<'e>(&self, e: &'e Expr) -> Option<(Placed<'e>, LiteralPlace)> {
        let at = self.fns.last()?.span.lo;
        let pred = self.structs.results.get(&at).copied()?;
        self.literal_place(e, pred, self.structs.result_types.get(&at))
    }

    /// The typed place `e` is the value of as the initialiser of the instance field `name` (`p: P
    /// = { ... }`), declared `ann`, of the class whose fields are being defined.
    pub(in crate::compile) fn field_literal<'e>(&self, name: &str, e: &'e Expr, ann: Option<&TsTypeAnn>) -> Option<(Placed<'e>, LiteralPlace)> {
        let Pred::Obj(c) = self.pred_of(&Expr::This(ThisExpr { span: Span::default() })) else { return None };
        self.literal_place(e, self.obj_field(c, name), ann.map(|t| &*t.type_ann))
    }

    /// The typed place `e` is the value of as the argument `i` of a call of `callee`: a parameter
    /// declared with the type, of a function of the module known at the call (`prepare::arg_places`:
    /// a name only the module's declaration binds, which it never assigns).
    pub(in crate::compile) fn arg_literal<'e>(&self, callee: &Expr, i: usize, e: &'e Expr) -> Option<(Placed<'e>, LiteralPlace)> {
        let Expr::Ident(id) = unparen(callee) else { return None };
        let name = id.sym.as_str();
        let (l, _) = self.find(name)?;
        if !matches!(l.b, Binding::Slot(_)) || l.kind == Kind::Global {
            return None;
        }
        let (at, ty) = self.structs.arg_places.get(name)?.get(i)?.as_ref()?;
        let pred = self.structs.bindings.get(at).copied()?;
        self.literal_place(e, pred, ty.as_ref())
    }

    /// The typed place `e`, an object literal, is the value of as an element of `arr`, an array
    /// predicted to hold objects of a type with typed properties (`Finger[]`): `arr.push(e)`'s
    /// argument (whatever `push` is at run time: its object is made in the layout), `arr[i] = e`'s
    /// value. The array's declared element type makes it a place declared with the type.
    pub(in crate::compile) fn element_literal<'e>(&self, arr: &Expr, e: &'e Expr) -> Option<(Placed<'e>, LiteralPlace)> {
        let Pred::ObjElems(i) = self.pred_of(arr) else { return None };
        if !matches!(unparen(e), Expr::Object(_)) {
            return None;
        }
        self.literal_place(e, Pred::Obj(i), None)
    }

    /// The typed place `e` is the value of as the property `name` of a literal made for `place` (a
    /// literal in a literal).
    pub(in crate::compile) fn member_literal<'e>(&self, place: &LiteralPlace, name: &str, e: &'e Expr) -> Option<(Placed<'e>, LiteralPlace)> {
        let pred = self.obj_field(place.obj, name);
        let ty = place.ty.as_ref().and_then(|t| self.structs.types.members(t, 0)).and_then(|ms| ms.into_iter().find(|m| m.name == name)).map(|m| m.ty);
        self.literal_place(e, pred, ty.as_ref())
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
                MemberProp::Ident(f) if self.recv_ok(&m.obj) && matches!(self.pred_of(&m.obj), Pred::Obj(_)) && self.pred_of(e) != Pred::None => {
                    Some(MemberRecv::Field(&m.obj, f.sym.to_string()))
                }
                MemberProp::Computed(c) if self.recv_ok(&m.obj) && matches!(self.pred_of(&m.obj), Pred::ObjElems(_)) && self.index_ok(&c.expr) => {
                    Some(MemberRecv::Elem(&m.obj, &c.expr))
                }
                _ => None,
            },
            Expr::Call(c) => {
                let Callee::Expr(callee) = &c.callee else { return None };
                let (Expr::Ident(h), [arg]) = (unparen(callee), &c.args[..]) else { return None };
                if arg.spread.is_some() || !self.recv_ok(&arg.expr) || !matches!(self.pred_of(&arg.expr), Pred::Obj(_)) || self.pred_of(e) == Pred::None {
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
        self.num_of(e).is_some() || self.spec_walk(e).is_some_and(|(t, _, _)| t != ETy::Dyn) || self.pure_recv(e) || (matches!(unparen(e), Expr::Bin(_)) && self.plain_arith(e))
    }

    /// The typed field `field` of what `recv` is predicted to be (docs/language.md, "Typed
    /// fields"): its slot (the compile's guess: the instruction proves it at run time) and kind.
    fn field_of(&self, recv: &Expr, field: &str) -> Option<(usize, Ty)> {
        match self.pred_of(recv) {
            Pred::Obj(i) => self.structs.objs[i].typed.iter().find(|(n, _, _)| n == field).map(|(_, slot, k)| (*slot, *k)),
            _ => None,
        }
    }

    /// The declared field the member `mem` reads or writes (docs/language.md, "Declared fields"):
    /// a name of the layout of the class whose instance its receiver is predicted to be, of any
    /// kind; its name's atom, the slot the compile guesses (the instruction proves it at run time),
    /// and its kind. The receiver is any expression: it is evaluated once, as the read as written
    /// evaluates it, and the instruction's slow path is the read as written. `TSUN_GUARDED=0`
    /// turns it off (a comparison).
    pub(in crate::compile) fn decl_field(&self, mem: &MemberExpr) -> Option<(u32, usize, Ty)> {
        let MemberProp::Ident(f) = &mem.prop else { return None };
        if !guarded_on() || self.structs.objs.is_empty() {
            return None;
        }
        let Pred::Obj(i) = self.pred_of(&mem.obj) else { return None };
        let (_, slot, kind) = self.structs.objs[i].layout.iter().find(|(n, _, _)| n == f.sym.as_str())?;
        Some((intern(f.sym.as_str()), (*slot).min(255), *kind))
    }

    /// Whether the compile predicts a typed field anywhere (a class's, an object type's).
    pub(super) fn any_fields(&self) -> bool {
        self.structs.typed_fields
    }

    /// The guarded field read `e` is, if it is one (see the module comment).
    pub(super) fn guard_of<'a>(&self, e: &'a Expr) -> Option<Guard<'a>> {
        if !self.any_fields() {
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
        if !matches!(p, Pred::Dense(..) | Pred::Typed(_) | Pred::ObjElems(_) | Pred::Array | Pred::Str) {
            return None;
        }
        let g = match (&m.prop, p) {
            // Any array's length and a typed array's (`GetLenW`).
            (MemberProp::Ident(f), Pred::Dense(..) | Pred::Typed(_) | Pred::ObjElems(_) | Pred::Array | Pred::Str) if f.sym == "length" => ElemGuard { recv: &m.obj, index: None, kind: Ty::I32, op: Op::GetLenW },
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
}








