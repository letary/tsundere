//! Struct classes (docs/language.md, "Struct classes") and the other predictions of what a value is
//! (docs/language.md, "Dense arrays"): a class that implements the SDK's `Struct` and declares its
//! fields `f64` / `i32` has one shape for life, each field in an inline slot that always holds a
//! number of its kind (`tsundere_core::structs`); an array of the dense kind `f64` / `i32` holds
//! numbers of that kind only, with no hole (`tsundere_core::dense`). This module owns what the
//! compiler knows of them and the code it makes from that:
//!
//! (In files: this one has the predictions and the guards a read is; `prepare.rs` what a compile
//! knows before it starts, `regions.rs` the regions and their guarded reads, `stores.rs` the guarded
//! writes and the dense stores, `rules.rs` the rules a strict compile reports.)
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

mod prepare;
mod regions;
mod rules;
mod stores;

use self::prepare::*;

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
    /// An array of any elements (`Hint::Array`): only its `length` is read by it.
    Array,
    /// A string (`Hint::String`): its `length`, and `charCodeAt`'s result a number.
    Str,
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
    /// The module makes a typed array by its class's name (`new Float32Array(n)`): a variable that
    /// starts with one is predicted one (`pred_of`), with no declaration.
    pub(super) typed_news: bool,
    /// The module-level bindings the module's code writes (`infer::module_writes`): a `let` not
    /// among them is a constant (a minifier makes a module's `const` a `let`).
    pub(super) module_written: Option<HashSet<String>>,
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
        !self.list.is_empty() || !self.bindings.is_empty() || !self.results.is_empty() || !self.objs.is_empty() || self.typed_news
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
            Hint::StructArray(p) => self.at.get(p).map_or(Pred::Array, |s| Pred::Elems(*s)),
            Hint::TypedArray(t) => Pred::Typed(*t),
            Hint::Array => Pred::Array,
            Hint::String => Pred::Str,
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
















impl Compiler {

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
        if !matches!(p, Pred::Dense(..) | Pred::Typed(_) | Pred::Elems(_) | Pred::Array | Pred::Str) {
            return None;
        }
        let g = match (&m.prop, p) {
            // Any array's length and a typed array's (`GetLenW`).
            (MemberProp::Ident(f), Pred::Dense(..) | Pred::Typed(_) | Pred::Elems(_) | Pred::Array | Pred::Str) if f.sym == "length" => ElemGuard { recv: &m.obj, index: None, kind: Ty::I32, op: Op::GetLenW },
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








