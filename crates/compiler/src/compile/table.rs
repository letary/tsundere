//! The declared types a bundler gives with its tree (`compile_tree`, `check`). The program's
//! modules declared them (`let x: f64`, `function f(a: i32): f64`); the bundler stripped the
//! syntax before linking and minifying, and kept each type by the place its node starts: a
//! variable's or a parameter's name, a function's node (`TypeTable`). The linker and the minifier keep
//! those places when they rename, move or rewrite a node, as they keep the places real names are
//! found by. The compiler takes an entry where an annotation would stand (`binding_ty`, `sig_of`)
//! and holds it to the rules of `typed`, every one of them: a table's type is an annotation's.
//!
//! What differs is what an error of those rules does (`Mode`):
//!
//! - **Lenient** (`compile_tree`): the tree is what the minifier made of the modules, and a type
//!   that held there may not hold in it: a function inlined into a function expression, a
//!   variable merged with another, a value of another kind flowing in, a step moved where the
//!   counter proof does not look. That is no error of the program. Each error names the entries it
//!   is about (a flow's place, a function's signature, a typed operand's variables: `blame`); they
//!   are dropped and the tree is compiled again, until a compile meets none. A dropped entry is a
//!   binding, a parameter or a result compiled untyped, as if never declared; what depended on it
//!   meets an error of its own in the next compile and is dropped in turn. An error that names no
//!   entry (one the compiler does not tell as a type error) drops every entry: the tree is then
//!   compiled as it would be without a table, and an error that remains is the tree's.
//! - **Checking** (`check`): the modules as the bundler parsed them, before linking. Every error is
//!   the program's, reported at its place in the source. Most errors let the compile go on (the
//!   flow compiled untyped), so one check reports each place once; an error that stops the
//!   compile ends the check with what it found.
//!
//! Why a kept type is sound: the compile that is kept met no error with its entries, so every
//! typed binding, parameter and result in it passed the checks an annotation passes: every flow
//! into it proved, no read before its declaration, a typed function declared at the module's
//! level and called only directly by name with exactly its parameters, every path returning. That
//! is the argument of `typed` for annotated source, which never relied on how the source was made:
//! it is the compiler's own pass over the tree it compiles, and the tree here is the one that runs.
//! The verifier then proves the typed operands from the bytecode alone, as for any module.
//!
//! The gates: a bundler's tree names the SDK's `f64` / `i32` by whatever the minifier calls them,
//! so the table names the functions (`TypeTable::gates`, by where each one's node starts), and a call
//! of the function declared there is the gate (`typed::gate`) when the declaration is the gate's
//! JS form, `return +x` / `return x | 0` (`gate_form`): the instruction then computes what the
//! function would.

use std::collections::{HashMap, HashSet};

use swc_common::{BytePos, Span};
use swc_ecma_ast::*;

use super::expr::unparen;
use super::typed::{Sig, Ty, ann_ty};
use super::Compiler;

/// A number type a program declared: `f64` (a double) or `i32` (an int32).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NumType {
    F64,
    I32,
}

impl NumType {
    pub(super) fn ty(self) -> Ty {
        match self {
            NumType::F64 => Ty::F64,
            NumType::I32 => Ty::I32,
        }
    }
}

/// The element type of a typed array, which a hint names by its class (`Float32Array` ...).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum TypedArray {
    Int8,
    Uint8,
    Uint8Clamped,
    Int16,
    Uint16,
    Int32,
    Uint32,
    Float32,
    Float64,
}

impl TypedArray {
    /// The typed array whose global constructor is called `name`.
    pub fn of_name(name: &str) -> Option<TypedArray> {
        Some(match name {
            "Int8Array" => TypedArray::Int8,
            "Uint8Array" => TypedArray::Uint8,
            "Uint8ClampedArray" => TypedArray::Uint8Clamped,
            "Int16Array" => TypedArray::Int16,
            "Uint16Array" => TypedArray::Uint16,
            "Int32Array" => TypedArray::Int32,
            "Uint32Array" => TypedArray::Uint32,
            "Float32Array" => TypedArray::Float32,
            "Float64Array" => TypedArray::Float64,
            _ => return None,
        })
    }
}

/// What a place is predicted to hold: a hint, never a type. The compiler guards what it reads by it, and a
/// place declared `f64[]` / `i32[]` converts the array stored into it (docs/language.md, "Dense
/// arrays"). A class is named by where its `Class` node starts.
#[derive(Clone, Debug, PartialEq)]
pub enum Hint {
    /// An instance of a class whose fields are declared with hints (`TypeTable::field_hints`).
    Class(BytePos),
    /// An object of an annotated type (an object literal type, an interface): each property's
    /// name and hint.
    Object(Vec<(String, Hint)>),
    /// A dense array of numbers of the type: `f64[]`, `i32[]`.
    DenseArray(NumType),
    /// An array of instances of the class (`Vec3[]`, `Enemy[]`): its elements are predicted as a
    /// place declared `Class` of it is.
    ClassArray(BytePos),
    /// An array of objects of an annotated type (`Finger[]` of an interface or an alias of an
    /// object type literal): its elements are predicted as a place declared with the type is.
    ObjectArray(Vec<(String, Hint)>),
    /// A typed array of the element type: `Float32Array`.
    TypedArray(TypedArray),
    /// An array of any other elements, or a tuple (`number[]`, `Enemy[]`, `[number, string]`):
    /// nothing is said of what it holds, only that its `length` is an array's, an int32.
    Array,
    /// A string (`string`): its `length` is an int32, and `s.charCodeAt(i)` a number.
    String,
    /// A number: a property of an object type or a field of an ordinary class declared `number`
    /// (or `f64` / `i32`, whose contract a class's field takes from `TypeTable::field_types`).
    /// Only a property's hint: a read of it off a predicted object is a converting read
    /// (docs/language.md, "Inference").
    Number,
    /// A number of the type by its declaration's contract: a property of an object type or an
    /// interface declared `f64` / `i32` and not optional (an optional one is a `Number`). Read as a
    /// `Number` is, and a typed field's read and write off a predicted object (docs/language.md,
    /// "Typed fields"); an object literal that is the value of a place of the type (a binding, a
    /// function's result, a field, a property of such a literal) is made in a typed layout, where
    /// the property's slot holds a number of the type (docs/objects.md, "Literal layouts"). Only a
    /// property's hint, in a `Hint::Object`.
    Typed(NumType),
}

/// The declared types a bundler hands over with its tree (`bytecode_tree`, `check`): what the
/// program's modules declared before the bundler stripped the syntax, linked and minified them.
///
/// Every entry is keyed by where a node of the tree starts (`span.lo`): a variable's or a
/// parameter's name (its `BindingIdent`), a function's node (a `Function`, an `ArrowExpr`), a
/// class's node (a `Class`). The linker and the minifier keep those places when they rename, move
/// or rewrite a node, as they keep the places the real names are found by, so an entry finds its
/// node in the bundle's tree; one whose node is gone is not used. An entry is held to the rules an
/// annotation is held to (docs/language.md, "Declared types"): in the bundle's tree what no
/// longer holds is dropped (`bytecode_tree`), in the modules as written it is the program's error
/// (`check`).
#[derive(Clone, Debug, Default)]
pub struct TypeTable {
    /// A variable's or a parameter's number type, by where its name starts.
    pub bindings: HashMap<BytePos, NumType>,
    /// A function's result's number type, by where the function's node starts.
    pub results: HashMap<BytePos, NumType>,
    /// The gates `f64(x)` / `i32(x)`, by where each one's `Function` node starts: a call of the
    /// function declared there converts as that gate does, when its body is the gate's JS form
    /// (`return +x`, `return x | 0`).
    pub gates: HashMap<BytePos, NumType>,
    /// A variable or a parameter declared with a hint (`Hint`), by where its name starts.
    pub hints: HashMap<BytePos, Hint>,
    /// A function's result declared with one, by where the function's node starts.
    pub result_hints: HashMap<BytePos, Hint>,
    /// The fields a class declares with a hint, by where the class's
    /// node starts: each field's name and hint, in order.
    pub field_hints: HashMap<BytePos, Vec<(String, Hint)>>,
    /// The instance fields a class declares `f64` / `i32` and not
    /// optional, by where the class's node starts: each field's name and number type
    /// (docs/language.md, "Typed fields"). Each keeps that contract where the tree defines it
    /// with an initialiser under a plain name (a lenient compile leaves another a hint, as its
    /// `field_hints` entry says; a check reports it).
    pub field_types: HashMap<BytePos, Vec<(String, NumType)>>,
    /// The locals a bundler made of an object's typed fields (it wrote an object that does not escape
    /// out as its fields: `new Vec3(a, b, c)` is `const v_x = a, v_y = b, v_z = c`), by the
    /// place the bundler gave each one's name: its field's number type. Such a local is what the
    /// field was: typed, and every value written to it converted as the field's write converts
    /// it (`ToF64` / `ToI32`; a typed value as it is). Nothing is proved of its flows and nothing
    /// refused: the conversion the bundler took out with the object is put back. (Many locals may
    /// share a place: a bundler names them by their class.)
    pub field_locals: HashMap<BytePos, NumType>,
    /// The function a call `x.m(...)` or a read `x.p` reaches, as far as the bundler knows, by where
    /// the member's name starts (`m`, `p`): a hint, never trusted (docs/language.md, "Inlined
    /// calls"). The compiler may put a small method's or getter's body at the site, behind a guard
    /// that proves at run time that the call or the read runs exactly that function, with the call
    /// or the read as written as the slow path (`inline.rs`). A wrong or stale entry costs the guard
    /// only.
    pub targets: HashMap<BytePos, Target>,
}

/// The function a member call or read reaches (`TypeTable::targets`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    /// Where the callee's `Function` node starts: the key `results` uses for it.
    pub func: BytePos,
    pub kind: TargetKind,
}

/// What the site does with its target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetKind {
    /// `x.m(...)` calls the method.
    Method,
    /// `x.p` runs the getter.
    Getter,
}

impl TypeTable {
    /// Whether the table gives the compile nothing to take: no number type, gate, typed field or
    /// hint. A tree with an empty table is compiled as it is.
    pub fn is_empty(&self) -> bool {
        self.bindings.is_empty()
            && self.results.is_empty()
            && self.gates.is_empty()
            && self.hints.is_empty()
            && self.result_hints.is_empty()
            && self.field_hints.is_empty()
            && self.field_types.is_empty()
            && self.field_locals.is_empty()
            && self.targets.is_empty()
    }
}

/// The declared types of a typed function a module imports (`check`): its parameters' in order
/// (`None`: not declared) and its result's.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Signature {
    pub params: Vec<Option<NumType>>,
    pub result: Option<NumType>,
}

/// What became of a table in the compile of a tree (`bytecode_tree`): the entries kept and those
/// left out, and counts of what the compiler made of them. The counts are a report for a bundler
/// to show (chisel's `CHISEL_TYPES_LOG`); no number of them is promised.
#[derive(Clone, Debug, Default)]
pub struct TableReport {
    /// The number types the file is compiled with (bindings, parameters, results): each was taken
    /// where the tree has its node.
    pub kept: usize,
    /// The gates the tree calls by their table entry.
    pub gates: usize,
    /// The entries left out, each with the first error that blamed it (`<file>:<line>:<column>:
    /// <what>`, at its place in the tree).
    pub dropped: Vec<(BytePos, String)>,
    /// The field reads compiled as guarded slot instructions.
    pub field_reads: usize,
    /// The field writes compiled as guarded slot instructions.
    pub field_writes: usize,
    /// Of the guarded field reads, those that were a call of a field's helper (`cx(v)`) or a `??`
    /// on the field.
    pub folded_reads: usize,
    /// The guarded reads of nodes a bundler made (no place in the sources): chisel's fusion's.
    pub synthetic_reads: usize,
    /// The reads of a predicted typed field a bundler made that stay property reads: alone in
    /// untyped code, where no region forms and the property cache is as fast as a guard.
    pub synthetic_property_reads: usize,
    /// The hints taken (`hints`, `result_hints`, `field_hints`, `field_types`): their node is in
    /// the tree.
    pub hints: usize,
    /// The places declared `f64[]` / `i32[]` whose stores convert the array (`ToDense`).
    pub dense_stores: usize,
    /// The element reads compiled as guarded instructions (a dense array's, a typed array's, an
    /// array's `length`).
    pub element_reads: usize,
    /// The element writes compiled as guarded instructions.
    pub element_writes: usize,
    /// The guarded reads of a member receiver (`this.vel` of `this.vel.x`).
    pub member_reads: usize,
    /// The locals typed by inference (no declaration says their type).
    pub inferred: usize,
    /// The converting reads made for them.
    pub converting_reads: usize,
    /// The regions made (each carries its code as written beside the typed code).
    pub regions: usize,
}

/// A conversion a declared type implies where the program wrote none (docs/language.md, "Declared
/// types"): a value that is no number flowing into a typed place, an `f64` into an `i32` place,
/// `x op= e` on an `i32` whose result is an `f64`. A compile of the source converts there itself;
/// the check hands each one to the bundler, which writes the gate into the module before it links
/// (`i32(e)` around the value; `x = i32(x op e)` for a compound assignment), so the linked tree
/// holds an explicit gate where the source had none and its lenient compile meets no flow it
/// would drop a type for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Implied {
    /// The value's expression, or the whole compound assignment.
    pub lo: BytePos,
    pub hi: BytePos,
    pub ty: NumType,
    /// `x op= e`: the gate goes around `x op e`.
    pub compound: bool,
}

/// What `check` found in a module: the errors of its declared types, and the conversions they
/// imply (`Implied`).
#[derive(Default, Debug)]
pub struct Checked {
    pub errors: Vec<String>,
    pub implied: Vec<Implied>,
}

/// How a compile holds a table's types (see the module comment).
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Mode {
    /// No table: the source's own annotations, whose first error is the compile's.
    Strict,
    Lenient,
    Checking,
}

/// What a compile made of its classes and predictions (`structs`, `TableReport`).
#[derive(Default)]
pub(super) struct Made {
    pub(super) reads: usize,
    pub(super) writes: usize,
    pub(super) folded: usize,
    pub(super) synthetic: usize,
    pub(super) synthetic_lone: usize,
    pub(super) hinted: usize,
    pub(super) dense_stores: usize,
    pub(super) elem_reads: usize,
    pub(super) elem_writes: usize,
    pub(super) member_reads: usize,
    pub(super) inferred: usize,
    pub(super) conv_reads: usize,
    pub(super) regions: usize,
}

/// One compile's view of the table.
pub(super) struct Table {
    pub(super) mode: Mode,
    types: TypeTable,
    /// The entries left out of this compile (an earlier one blamed them).
    dropped: HashSet<BytePos>,
    /// The entries this compile took.
    pub(super) used: HashSet<BytePos>,
    /// The gates this compile recognised.
    pub(super) gates_used: usize,
    /// The type errors met (Lenient and Checking): the message and the entries it blames. An
    /// error that blames none is an annotation's (a tree that has its own).
    pub(super) errors: Vec<(String, Vec<BytePos>)>,
    /// The conversions the types implied (Checking: what `check` hands the bundler).
    pub(super) implied: Vec<Implied>,
    /// What the compile made of the classes and the predictions.
    pub(super) made: Made,
}

impl Table {
    pub(super) fn none() -> Table {
        Table::new(Mode::Strict, TypeTable::default(), HashSet::new())
    }

    pub(super) fn new(mode: Mode, types: TypeTable, dropped: HashSet<BytePos>) -> Table {
        Table { mode, types, dropped, used: HashSet::new(), gates_used: 0, errors: Vec::new(), implied: Vec::new(), made: Made::default() }
    }

    /// Whether a typed place converts what flows into it with no gate written (`Implied`): the
    /// source's own compile and its check. The linked tree's lenient compile does not: a flow of
    /// another kind there is what the minifier made (a variable merged with another), and the
    /// type is dropped, as ever; the flows the source had came with their gates written.
    pub(super) fn implies(&self) -> bool {
        self.mode != Mode::Lenient
    }

    /// Notes a conversion a type implied, once (a construct may be compiled twice).
    pub(super) fn imply(&mut self, span: Span, ty: Ty, compound: bool) {
        if self.mode != Mode::Checking || span.is_dummy() {
            return;
        }
        let ty = if ty == Ty::I32 { NumType::I32 } else { NumType::F64 };
        let i = Implied { lo: span.lo, hi: span.hi, ty, compound };
        if !self.implied.contains(&i) {
            self.implied.push(i);
        }
    }

    /// Errors are noted and the compile goes on where it can (`Compiler::type_error`).
    pub(super) fn collecting(&self) -> bool {
        self.mode != Mode::Strict
    }

    /// The table's types.
    pub(super) fn types(&self) -> &TypeTable {
        &self.types
    }

    /// Whether an earlier compile left the entry at `at` out.
    pub(super) fn is_dropped(&self, at: BytePos) -> bool {
        self.dropped.contains(&at)
    }

    fn take(&mut self, map: fn(&TypeTable) -> &HashMap<BytePos, NumType>, at: BytePos) -> Option<(Ty, BytePos)> {
        if at.is_dummy() || self.dropped.contains(&at) {
            return None;
        }
        let t = map(&self.types).get(&at)?.ty();
        self.used.insert(at);
        Some((t, at))
    }
}

/// Whether `f` is the JS form of the gate `t`: one plain parameter and `return +x` (`f64`) or
/// `return x | 0` (`i32`), so that the gate's instruction computes what a call would.
fn gate_form(f: &Function, t: NumType) -> bool {
    let ([p], Some(body)) = (&f.params[..], &f.body) else { return false };
    let Pat::Ident(param) = &p.pat else { return false };
    let [Stmt::Return(ReturnStmt { arg: Some(e), .. })] = &body.stmts[..] else { return false };
    if f.is_generator || f.is_async {
        return false;
    }
    let is_param = |e: &Expr| matches!(unparen(e), Expr::Ident(id) if id.sym == param.id.sym);
    let is_zero = |e: &Expr| matches!(unparen(e), Expr::Lit(Lit::Num(n)) if n.value == 0.0);
    match (t, unparen(e)) {
        (NumType::F64, Expr::Unary(u)) => u.op == UnaryOp::Plus && is_param(&u.arg),
        (NumType::I32, Expr::Bin(b)) => {
            b.op == BinaryOp::BitOr && ((is_param(&b.left) && is_zero(&b.right)) || (is_zero(&b.left) && is_param(&b.right)))
        }
        _ => false,
    }
}

impl Compiler {
    /// The declared type of the name `id` binds: its annotation, else the table's entry for it,
    /// with that entry's key.
    pub(super) fn binding_ty(&mut self, id: &BindingIdent) -> (Ty, Option<BytePos>) {
        match ann_ty(id.type_ann.as_deref()) {
            Ty::Dyn => match self.table.take(|t| &t.bindings, id.id.span.lo) {
                Some((t, at)) => (t, Some(at)),
                None => (Ty::Dyn, None),
            },
            t => (t, None),
        }
    }

    /// The table's type for the binding whose name starts at `at`, without taking the entry: what
    /// the inference sees (`infer`). A typed field written out as a local has its field's.
    pub(super) fn table_ty(&self, at: BytePos) -> Ty {
        if at.is_dummy() || self.table.is_dropped(at) {
            return Ty::Dyn;
        }
        let types = self.table.types();
        types.bindings.get(&at).or_else(|| types.field_locals.get(&at)).map_or(Ty::Dyn, |t| t.ty())
    }

    /// The type of the local `id` when a bundler made it of a typed field
    /// (`TypeTable::field_locals`), with its entry.
    pub(super) fn field_local(&mut self, id: &BindingIdent) -> Option<(Ty, BytePos)> {
        self.table.take(|t| &t.field_locals, id.id.span.lo)
    }

    /// The table's entry for the name `id` declares (a `var`'s, which cannot be typed: `vars`).
    pub(super) fn table_binding(&mut self, id: &Ident) -> Option<BytePos> {
        self.table.take(|t| &t.bindings, id.span.lo).map(|(_, at)| at)
    }

    /// The declared types of a function whose node starts at `lo`, from its annotations and the
    /// table.
    pub(super) fn sig_of(&mut self, params: &[Pat], ret: Option<&TsTypeAnn>, lo: BytePos) -> Sig {
        let mut sig = Sig { params: Vec::with_capacity(params.len()), ret: Ty::Dyn, param_keys: Vec::new(), ret_key: None };
        for p in params {
            let (t, key) = match p {
                Pat::Ident(id) => self.binding_ty(id),
                _ => (Ty::Dyn, None),
            };
            sig.params.push(t);
            sig.param_keys.push(key);
        }
        sig.ret = ann_ty(ret);
        if sig.ret == Ty::Dyn
            && let Some((t, at)) = self.table.take(|t| &t.results, lo)
        {
            sig.ret = t;
            sig.ret_key = Some(at);
        }
        sig
    }

    /// The gate a module-level function declaration is by the table, if it has the gate's form.
    pub(super) fn table_gate(&mut self, f: &Function) -> Option<Ty> {
        let t = *self.table.types.gates.get(&f.span.lo).filter(|_| !f.span.lo.is_dummy())?;
        if !gate_form(f, t) {
            return None;
        }
        self.table.gates_used += 1;
        Some(t.ty())
    }

    /// An error of the declared types at `span`, blaming the table's entries `blame`, as the
    /// message an `Err` carries. Noted in a lenient or checking compile (`Table::errors`).
    pub(super) fn type_error(&mut self, span: Span, msg: &str, blame: Vec<BytePos>) -> String {
        let m = self.err(span, msg);
        // A place some constructs check twice is noted once.
        if self.table.collecting() && !self.table.errors.iter().any(|(e, _)| *e == m) {
            self.table.errors.push((m.clone(), blame));
        }
        m
    }

    /// An error the compile can go on after: in a lenient or checking compile it is noted and
    /// `Ok`, the caller compiling the construct untyped; otherwise it is the `Err`.
    pub(super) fn type_note(&mut self, span: Span, msg: &str, blame: Vec<BytePos>) -> Result<(), String> {
        let m = self.type_error(span, msg, blame);
        if self.table.collecting() { Ok(()) } else { Err(m) }
    }

    /// The entry the binding `name` (seen from here) has its type by.
    pub(super) fn blame_var(&self, name: &str) -> Vec<BytePos> {
        match self.find(name) {
            Some((l, _)) => l.from.into_iter().collect(),
            None => Vec::new(),
        }
    }

    /// The entries of the signature of the typed function in `slot`.
    pub(super) fn blame_fn(&self, slot: usize) -> Vec<BytePos> {
        self.sigs.get(&slot).map(|s| s.keys()).unwrap_or_default()
    }
}
