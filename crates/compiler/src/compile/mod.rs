//! SWC AST -> register bytecode, in one pass per function.
//!
//! Registers: parameters first, then block-scoped locals as they are declared, then temporaries
//! on a stack above them. Register 0 of every function is `this`; parameters start at 1.
//!
//! The modules, by what they own:
//!
//! - this file: the entry point, the per-function state (`FnCtx`) and the plumbing: emitting
//!   instructions, allocating registers, constants and array templates, jump patches.
//! - `scope`: bindings and name resolution (registers, cells, module slots, upvalues), and the
//!   `Captures` pass that decides which locals live in cells.
//! - `stmt`: functions, blocks and statements.
//! - `vars`: `var`, hoisted to its function. `params`: parameter lists with defaults, patterns or
//!   a rest parameter.
//! - `switch`, `loops` (`do..while`, `for..of`, `for..in`), `labels` (labelled statements and
//!   the targets of `break` / `continue`).
//! - `tries`: `throw`, `try` (the handler table, `finally` by duplication) and the jumps that
//!   leave a `try`.
//! - `expr`: expressions into registers (operators, calls, `new`, member reads, function, object
//!   and array literals), and the register rules every code generator keeps.
//! - `assign`: `=`, `op=`, `++` / `--` on variables and members.
//! - `patterns`: destructuring, in declarations, parameters, assignments and loop heads.
//! - `operators`: `??`, `&&=` / `||=` / `??=`, the comma operator, `void`, `==` / `!=`.
//!   `chain`: optional chaining. `spread`: spread in calls, `new` and array literals.
//! - `cond`: conditions and comparisons, compiled to jumps.
//! - `objects`: `this`, function and arrow expressions (their names, a named function's own
//!   name), object literals (methods, accessors, computed keys, spread), `in`, `delete`, `new`.
//! - `class`: classes: the constructor and its prologue, members, fields, `super`. `private`:
//!   private names (`#x`), their scopes and the code that reads, writes and tests them.
//! - `strings`: string literals (constants), template literals, string literals as member keys,
//!   `typeof`.
//! - `typed`: the declared types `f64` / `i32`: the type of an expression, the checked flows
//!   into typed places, the gates, the code for typed operands. `table`: the declared types a
//!   bundler gives with its tree, and what an error of theirs does (`compile_tree`, `check`).
//! - `inline`: a small method's or getter's body put where a call or a read reaches it, behind a
//!   guard (`TypeTable::targets`, `TSUN_INLINE_OWN`).
//! - `counter`: the range proof that lets an `i32` loop counter step without a wrap.
//! - `infer`: the types of the locals that declare none, decided before a function is compiled.
//!   `convert`: the converting reads of the values that flow into them.
//! - `structs`: the predictions: what the compiler predicts a value is (an instance of a class with
//!   typed fields, a dense or typed array, an object of a type), and the guarded field
//!   reads and writes, and the typed code around them, it makes from that.
//! - `unsupported`: the forms rejected before compiling (generators, async, ...).
//!
//! Operand fields: the encoders (`tsundere_core::opcode::enc_*`) do not check widths, and a value past
//! its field lands in the next one. Every number the input can make arbitrarily large (a
//! constant, module slot or proto index, an upvalue index or count, a jump offset) goes through
//! the helper of its field kind here (`field8`, `bx`, `sj`, `aux`), which rejects the program as
//! too large. Registers are bounded by `alloc`, counts of operands by their own checks.
//!
//! In a debug build every statement ends with the register watermark where it began
//! (`stmt`): a mark / release slip would otherwise be silent.

mod assign;
mod chain;
mod class;
mod cond;
mod convert;
mod counter;
mod enums;
mod expr;
mod fresh;
mod generators;
mod hoist;
mod host;
mod infer;
mod inline;
mod labels;
mod loops;
mod objects;
mod operators;
mod params;
mod patterns;
mod private;
mod scope;
mod spread;
mod stmt;
mod strings;
mod structs;
mod switch;
mod table;
mod tries;
mod typed;
mod unsupported;
mod vars;
mod wrapper;

use tsundere_core::opcode::{Op, enc_abc, enc_abx, enc_j};
use tsundere_core::{Handler, Module, Pos, Proto, Source, Value};
use std::collections::{HashMap, HashSet};
use swc_common::{BytePos, FileName, SourceFile, SourceMap, Span, Spanned, sync::Lrc};
use swc_ecma_ast::*;
use swc_ecma_parser::{EsSyntax, Parser, StringInput, Syntax, TsSyntax};

use scope::{Binding, Captures, Kind, Local};
use table::{Mode, Table};
use tries::TryCtx;
use typed::{Sig, Ty};

pub use host::{HostElem, HostFunction, HostImports, HostParam, HostSignature, HostType};
pub use table::{Hint, NumType, Signature, TableReport, Target, TargetKind, TypeTable, TypedArray};

type R<T> = Result<T, String>;

/// A jump whose target is not known yet: the position of its instruction.
enum Patch {
    /// A conditional jump; the offset goes into the AUX word.
    Aux(usize),
    Jmp(usize),
    /// A typed field's guard (`structs`): the miss offset is its last word.
    Field(usize),
    /// `NewStruct` (`fresh`): the miss offset is its last word.
    Struct(usize),
    /// An inlined body's guard (`inline`): the miss offset is its last word.
    Guard(usize),
}

/// Where a `break` or a `continue` goes: the jumps to it, patched when it is known, and the
/// tries open there (a jump leaves the ones above, `leave_tries`). `labels` name it; `plain`: a
/// `break` without a label may go there (a loop or a `switch`, not a labelled block).
struct JumpTarget {
    jumps: Vec<Patch>,
    tries: usize,
    labels: Vec<String>,
    plain: bool,
}

/// How deep the stacks that name resolution and the jump statements see are at one point. A copy
/// of a `finally` is compiled with the stacks cut back to its `try`'s (`hide_above`), as if it
/// were written there: it sees neither the scopes nor the loops between the `try` and the jump
/// it is inlined at. Labels live on the jump targets, so cutting those hides them too.
#[derive(Clone, Copy)]
struct Depth {
    scopes: usize,
    breaks: usize,
    continues: usize,
}

/// What `hide_above` took off the stacks, for `unhide`.
struct Hidden {
    scopes: Vec<Vec<Local>>,
    breaks: Vec<JumpTarget>,
    continues: Vec<JumpTarget>,
}

#[derive(Clone, Copy, PartialEq)]
enum FnKind {
    /// The module's top level: its declarations are module slots.
    Main,
    Function,
    /// An arrow function: `this`, `super` and the new target are the enclosing function's.
    Arrow,
    /// A method, a getter or a setter (of a class or an object literal), and the functions a
    /// class runs its fields in: not a constructor.
    Method,
    /// A class's constructor (`class.rs` adds its prologue).
    Ctor,
}

struct FnCtx {
    /// (instruction, place in the source map): where each statement's code starts (`finish_fn`
    /// keeps those a stack can ask for).
    positions: Vec<(u32, BytePos)>,
    name: String,
    kind: FnKind,
    /// The function's source, where an error about the whole function points.
    span: Span,
    code: Vec<u32>,
    k: Vec<Value>,
    /// Numeric constants by their bits.
    kmap: HashMap<u64, usize>,
    /// String constants by their units (`strings`).
    kstr: HashMap<Vec<u16>, usize>,
    /// BigInt constants by their decimal text (`bigint_lit`).
    kbig: HashMap<String, usize>,
    /// The array templates (`Proto::arrays`), and each one's index by its values' bits.
    arrays: Vec<Box<[Value]>>,
    karr: HashMap<Vec<u64>, usize>,
    scopes: Vec<Vec<Local>>,
    next: usize,
    max: usize,
    /// What a `break` leaves, innermost last: every loop and `switch`, and labelled statements.
    breaks: Vec<JumpTarget>,
    /// What a `continue` continues, innermost last: every loop.
    continues: Vec<JumpTarget>,
    /// The labels of the loop about to be compiled, which its targets take (`labels`).
    labels: Vec<String>,
    /// The tries being compiled, outermost first (`tries`).
    tries: Vec<TryCtx>,
    /// The handler table so far, innermost first.
    handlers: Vec<Handler>,
    rets: Vec<usize>,
    nparams: usize,
    /// Names the nested functions mention: a local with one of them is a cell.
    captured: HashSet<String>,
    /// The cells this function's closure captures: (name, from the parent's register, index).
    upvals: Vec<(String, bool, usize)>,
    /// The declared result type.
    ret: Ty,
    /// The declared types of a typed module-level function (`Proto::sig`).
    sig: Option<Sig>,
    /// Its `length` (the parameters before the first default or the rest) and whether the last
    /// parameter is a rest parameter (`params`).
    length: usize,
    rest: bool,
    /// Loop counter steps proven not to overflow (`prove_counter`), with the counter's register,
    /// while their loop is being compiled.
    proven: HashMap<Span, usize>,
    /// What kind of function the proto is (`tsundere_core`'s `func::CTOR`, ...: `Proto::flags`), and
    /// how many properties its instances are expected to get (`Proto::inst_slots`).
    flags: u8,
    inst_slots: u8,
    /// A class member's or a constructor's place in its class (`class.rs`).
    class: Option<class::FnClass>,
    /// A generator function: `yield` is an expression in it (`generators.rs`).
    generator: bool,
    /// An async function: `await` is an expression in it.
    asynk: bool,
    /// A function the compiler made (`class::synth_fn`): no node of the tree starts at its span.
    synthetic: bool,
    /// The types the inference decided for its locals (`infer`).
    inferred: HashMap<usize, infer::Decided>,
    /// The converting reads' stubs its statements have pending (`convert`).
    stubs: Vec<convert::Stub>,
    /// Its typed parameters are gates at its entry (`objects::gated`).
    gated: bool,
    /// Its `NewStruct`s of a class whose constructor was not compiled yet: where each one is, and
    /// the class (`fresh`).
    struct_fixups: Vec<(usize, BytePos)>,
    /// The declared kinds of the values its instructions work on (`Proto::hints`): an element
    /// instruction's place and the kind of array its receiver was declared, a `length`'s and the
    /// kind of its receiver, a sum's or a relational compare's and a string's (`emit`,
    /// `declared_kind`).
    hints: Vec<(usize, u8)>,
    /// The kind each register's value was declared, 0 for none: set where an expression is read
    /// into a register (`expr_any`), cleared where a register is handed out again (`alloc`).
    reg_hint: [u8; 256],
    /// The code's length when a place in it was last asked for (`here`: a jump's target, a
    /// statement's position, a stub's way back): an instruction there may be jumped to.
    label: usize,
    /// Its inlined bodies' guards (`inline`): where each is, and the function it names.
    inline_fixups: Vec<(usize, BytePos)>,
    /// The words its inlined bodies added, and the functions inlined into it (at any depth).
    inlined_words: usize,
    inlined: Vec<BytePos>,
    /// Where the last element read that may grow into a `GetNumsF` is, when it is the last
    /// instruction (`convert::get_num_imm`).
    last_num: usize,
    /// The same for a `GetElemI` that may grow into a `GetElems` (`expr::get_elem_imm`).
    last_elem: usize,
}

enum Body<'a> {
    Block(&'a [Stmt]),
    Expr(&'a Expr),
}

pub struct Compiler {
    cm: Lrc<SourceMap>,
    /// The sources the positions of the functions' instructions name (`tsundere_core::trace`).
    locator: Locator,
    fns: Vec<FnCtx>,
    protos: Vec<Proto>,
    /// Each proto's debug information but its sources: where its function starts (what its real
    /// name is found by) and its positions.
    debug: Vec<(BytePos, Vec<Pos>)>,
    slots: Vec<String>,
    /// The module-level functions with typed parameters or result, by slot.
    sigs: HashMap<usize, Sig>,
    /// The module-level functions a bundler's table names as gates, by slot (`table`).
    gates: HashMap<usize, Ty>,
    /// A bundler's declared types, and what this compile made of them (`table`).
    table: Table,
    /// What the typed module slots hold (`tsundere_core::SlotTy`): a typed variable's type, a typed
    /// function's index. Every other slot holds any value.
    slot_types: HashMap<usize, tsundere_core::SlotTy>,
    /// What the next function compiled gets before its parameters (`objects::Pending`).
    pending: Option<objects::Pending>,
    /// The next function compiled is a generator function (`function*`): taken by `function`.
    next_generator: bool,
    /// The next function compiled is an async function: taken by `function`.
    next_async: bool,
    /// The next function compiled is called as a value with typed parameters, which are gates at
    /// its entry (`objects::gated`): taken by `function`.
    next_gated: bool,
    /// The `length` of the next function compiled, which was rewritten to take its arguments as
    /// one array (`params::with_arguments`): taken by `function`.
    arguments_length: Option<usize>,
    /// The private names of the classes being compiled, the innermost last (`private`).
    privates: Vec<private::PrivScope>,
    /// How many classes the module has had so far: each one's number names its private bindings.
    classes: usize,
    /// How many object literals with a home object for `super` the module has had so far: each
    /// one's number names its binding (`objects`).
    literals: usize,
    /// The classes, the predictions and what was made of them (`structs`).
    structs: structs::Structs,
    /// The guards of the region being compiled typed (`structs::region`), whose misses go to the
    /// region's code as written.
    spec: Option<Vec<Patch>>,
    /// The code as written of a region is being compiled: no region in it.
    no_spec: bool,
    /// An index of a guarded element read is being compiled (`structs::index_reg`): arithmetic on
    /// typed operands is the generic instructions', whose int32 fast path an index wants (a typed
    /// sum of int32s is a double, three instructions where the generic one is one).
    index_arith: bool,
    /// A converting tree is being typed or compiled (`convert`): its guarded reads convert on a
    /// miss, its numeric calls are typed.
    conv_view: bool,
    /// This compile infers the types of locals that declare none (`infer`), and the walk doing it.
    infer_on: bool,
    /// Nothing in the module writes or declares a `Math`: its `Math` is the realm's throughout, so
    /// a constant of it is the number (`expr::math_const`).
    math_fixed: bool,
    walk: Option<infer::Walk>,
    /// The constructor of each class whose instances get nothing but its layout's fields with
    /// constant initialisers (`fresh::Direct`), by where its node starts: what a `NewStruct` names
    /// (`fresh`).
    struct_ctors: HashMap<BytePos, usize>,
    /// The `NewStruct`s of finished functions that name a constructor compiled after them: the
    /// function, where the instruction is, the class (`fresh::fix_new_structs`).
    struct_fixups: Vec<(usize, usize, BytePos)>,
    /// What the module imports from its host (`host`), and the slot of each import.
    imports: tsundere_core::imports::Imports,
    host_slots: HashMap<usize, host::HostSlot>,
    /// The methods and getters this compile may inline, the sites it may inline them at, and its
    /// guards to fix (`inline`).
    inline: inline::Inline,
}

/// The real names of a tree's functions (`compile_tree`): what a stack shows for the function
/// whose node starts at the place (a `Function`'s, an `ArrowExpr`'s or a `Constructor`'s span's
/// `lo`), where a bundler renamed it.
pub type RealNames = HashMap<BytePos, String>;

/// The tree of the module in `src`, a file of the source map `cm` its spans belong to. `name` is
/// its file name: a `.ts` file is parsed as TypeScript, anything else as JavaScript (`a < b >
/// (c)` is a call in one and two comparisons in the other).
pub fn parse(cm: &Lrc<SourceMap>, src: &str, name: &str) -> R<swc_ecma_ast::Module> {
    let fm = cm.new_source_file(Lrc::new(FileName::Custom(name.into())), src.to_string());
    // Decorators parse, so that the class compiler can reject them by name.
    let syntax = if name.ends_with(".ts") {
        Syntax::Typescript(TsSyntax { decorators: true, ..TsSyntax::default() })
    } else {
        Syntax::Es(EsSyntax { decorators: true, ..EsSyntax::default() })
    };
    let mut parser = Parser::new(syntax, StringInput::from(&*fm), None);
    let module = parser.parse_module().map_err(|e| {
        let loc = cm.lookup_char_pos(e.span().lo);
        format!("{name}:{}:{}: {}", loc.line, loc.col_display + 1, e.kind().msg())
    })?;
    // What the parser could read past but JS does not allow (an escaped keyword as a name, a
    // rest parameter with a default): the first of them is the program's error.
    if let Some(e) = parser.take_errors().into_iter().next() {
        let loc = cm.lookup_char_pos(e.span().lo);
        return Err(format!("{name}:{}:{}: {}", loc.line, loc.col_display + 1, e.kind().msg()));
    }
    Ok(module)
}

/// Compiles the module in `src` (`parse`): its one source is the script, named `name`.
/// `globals` are the names of the global bindings, which become its first slots in this order:
/// the embedder's realm (`Realm::global_names`), which the VM fills them from.
pub fn compile(src: &str, name: &str, globals: &[&str]) -> R<Module> {
    compile_host(src, name, globals, &HostImports::default())
}

/// `compile` with what is declared of the host's functions besides the source's own ambient
/// modules (`host`; a declaration of both is `host`'s).
pub fn compile_host(src: &str, name: &str, globals: &[&str], host: &HostImports) -> R<Module> {
    let cm: Lrc<SourceMap> = Default::default();
    let module = parse(&cm, src, name)?;
    let (module, _) = compile_with(&module, &cm, globals, None, true, Table::none(), None, name.ends_with(".ts"), host);
    Ok(module?.expect("a strict compile builds its module"))
}

/// How many times `compile_tree` compiles a tree whose table's types meet errors, dropping the
/// entries each compile blames, before it drops all of them.
const LENIENT_PASSES: usize = 8;

/// Compiles a module's tree as a bundler made it: `cm` is the source map its spans belong to,
/// so a position is the file, line and column of the source a statement came from, and an error
/// is `<file>:<line>:<column>: <what>` there. A node with a dummy span takes the position of
/// what precedes it. `names` are the real names a stack shows for the functions (`RealNames`);
/// a function not in it is shown by its own name, which stays its `name` property either way.
/// The module's top level is compiled as a script's (`globals` as `compile`'s).
///
/// `types` are the declared types the bundler collected from the modules (`TypeTable`), taken
/// leniently: an entry the tree no longer bears out is dropped, the tree compiled again (`table`),
/// and what became of them is the second result. An empty table compiles the tree as it is.
pub fn compile_tree(module: &swc_ecma_ast::Module, cm: &Lrc<SourceMap>, globals: &[&str], names: &RealNames, types: &TypeTable, host: &HostImports) -> R<(Module, TableReport)> {
    let mode = if types.is_empty() { Mode::Strict } else { Mode::Lenient };
    // Each dropped entry, with the first error that blamed it.
    let mut dropped: HashMap<BytePos, String> = HashMap::new();
    for pass in 0.. {
        let table = Table::new(mode, types.clone(), dropped.keys().copied().collect());
        let (r, t) = compile_with(module, cm, globals, Some(names), false, table, None, true, host);
        if t.errors.is_empty()
            && let Ok(m) = r
        {
            let made = &t.made;
            let mut out = TableReport {
                // The number types (a struct class taken is an entry of `used` as well).
                kept: t.used.iter().filter(|at| !types.structs.contains_key(at)).count(),
                gates: t.gates_used,
                dropped: dropped.into_iter().collect(),
                structs: made.structs,
                predictions: made.predicted,
                field_reads: made.reads,
                field_writes: made.writes,
                folded_reads: made.folded,
                synthetic_reads: made.synthetic,
                synthetic_property_reads: made.synthetic_lone,
                hints: made.hinted,
                dense_stores: made.dense_stores,
                element_reads: made.elem_reads,
                element_writes: made.elem_writes,
                member_reads: made.member_reads,
                inferred: made.inferred,
                converting_reads: made.conv_reads,
                regions: made.regions,
            };
            out.dropped.sort();
            return Ok((m.expect("a compile without errors builds its module"), out));
        }
        // The entries to drop: those the errors blame. An error that blames none (or one the
        // compiler does not tell as a type error) drops every entry this compile took, as do
        // errors past the last pass: what fails then is the tree's own.
        let mut blamed = Vec::new();
        let mut unattributed = r.err();
        for (msg, blame) in t.errors {
            if blame.is_empty() {
                unattributed.get_or_insert(msg);
            } else {
                blamed.extend(blame.into_iter().filter(|k| !dropped.contains_key(k)).map(|k| (k, msg.clone())));
            }
        }
        if blamed.is_empty() || pass >= LENIENT_PASSES {
            let why = unattributed.unwrap_or_else(|| "too many compiles dropping types".to_string());
            if t.used.is_empty() {
                return Err(why);
            }
            blamed = t.used.into_iter().map(|k| (k, why.clone())).collect();
        }
        for (k, why) in blamed {
            dropped.entry(k).or_insert(why);
        }
    }
    unreachable!()
}

/// The errors of the declared types in a module as a bundler parsed it, before linking (the
/// author's errors, `<file>:<line>:<column>: <what>` at their place in the source): `types` are
/// the bundler's table (`TypeTable`), held as strictly as annotations, and `imports` the typed
/// functions the module imports, by their local names. The module's `import` and `export`
/// declarations are taken for what they bind; an error that is not one of the types (what the
/// compiler does not support) ends the check, unreported: compiling the bundle reports it.
pub fn check(module: &swc_ecma_ast::Module, cm: &Lrc<SourceMap>, globals: &[&str], types: &TypeTable, imports: &HashMap<String, Signature>, host: &HostImports) -> Vec<String> {
    let table = Table::new(Mode::Checking, types.clone(), HashSet::new());
    let (_, t) = compile_with(module, cm, globals, None, false, table, Some(imports), true, host);
    t.errors.into_iter().map(|(msg, _)| msg).collect()
}

/// Where a place of the source map is: its file, a line and a column. The sources a module's
/// positions name are the files in the order the compiler first finds a statement in them.
struct Locator {
    cm: Lrc<SourceMap>,
    /// The sources are the script itself (`Source::script`), as they are when compiled from text.
    script: bool,
    sources: Vec<Source>,
    /// Each file's index in `sources`, by where it starts in the source map.
    known: HashMap<BytePos, u32>,
    /// The file of the last place found: most places are in the file of the one before.
    last: Option<(Lrc<SourceFile>, u32)>,
}

/// The file of the source map that holds `pos`, when it is a place of one (not a dummy span's, nor
/// one of those it reserves).
fn file_of(cm: &SourceMap, pos: BytePos) -> Option<Lrc<SourceFile>> {
    if pos.is_dummy() || pos.is_reserved_for_comments() || pos == BytePos::SYNTHESIZED {
        return None;
    }
    let files = cm.files();
    let at = files.partition_point(|f| f.start_pos <= pos).checked_sub(1)?;
    files.get(at).filter(|f| f.contains(pos)).cloned()
}

impl Locator {
    /// The source, line and column (from 1, the column in bytes) of `pos`.
    fn locate(&mut self, pos: BytePos) -> Option<(u32, u32, u32)> {
        let (file, source) = match &self.last {
            Some((f, s)) if !pos.is_dummy() && f.contains(pos) => (f.clone(), *s),
            _ => {
                let f = file_of(&self.cm, pos)?;
                let s = match self.known.get(&f.start_pos) {
                    Some(s) => *s,
                    None => {
                        self.sources.push(Source::new(&f.name.to_string(), self.script));
                        let s = self.sources.len() as u32 - 1;
                        self.known.insert(f.start_pos, s);
                        s
                    }
                };
                self.last = Some((f.clone(), s));
                (f, s)
            }
        };
        let line = file.lookup_line(pos)?;
        let start = file.analyze().lines[line];
        Some((source, line as u32 + 1, (pos - start).0 + 1))
    }
}

/// One compile of `module` with `table`, which comes back with what the compile made of it. The
/// module is `None` when the compile has nothing to build: a check, or a table's errors met.
/// `imports`: a check's (`check`), whose `import` and `export` declarations are taken. `infer`:
/// the compile infers the types of locals (`infer`: a TypeScript source, a bundler's tree).
#[allow(clippy::too_many_arguments)]
fn compile_with(module: &swc_ecma_ast::Module, cm: &Lrc<SourceMap>, globals: &[&str], names: Option<&RealNames>, script: bool, table: Table, imports: Option<&HashMap<String, Signature>>, infer: bool, host: &HostImports) -> (R<Option<Module>>, Table) {
    let locator = Locator { cm: cm.clone(), script, sources: Vec::new(), known: HashMap::new(), last: None };
    let mut c = Compiler { cm: cm.clone(), locator, fns: Vec::new(), protos: Vec::new(), debug: Vec::new(), slots: Vec::new(), sigs: HashMap::new(), gates: HashMap::new(), table, slot_types: HashMap::new(), pending: None, next_generator: false, next_async: false, next_gated: false, arguments_length: None, privates: Vec::new(), classes: 0, literals: 0, structs: Default::default(), spec: None, no_spec: false, index_arith: false, conv_view: false, infer_on: infer, math_fixed: !expr::binds_math(module), walk: None, struct_ctors: HashMap::new(), struct_fixups: Vec::new(), imports: Default::default(), host_slots: HashMap::new(), inline: Default::default() };
    let r = c.module(module, globals, names, imports, host);
    (r, c.table)
}

impl Compiler {
    /// `compile_with`'s compile.
    fn module(&mut self, module: &swc_ecma_ast::Module, globals: &[&str], names: Option<&RealNames>, imports: Option<&HashMap<String, Signature>>, host: &HostImports) -> R<Option<Module>> {
        let c = self;
        // TypeScript's enums, as the statements `tsc` emits for them (`enums`).
        let lowered = enums::lower(module).map_err(|(span, what)| c.err(span, &what))?;
        let module = lowered.as_ref().unwrap_or(module);
        // The early errors of private names first: JS reports them whatever else the module has.
        if let Some((span, what)) = private::Early::of(module) {
            return Err(c.err(span, &what));
        }
        if let Some((span, what)) = unsupported::Unsupported::of(module) {
            return Err(c.err(span, what));
        }
        let mut stmts = Vec::new();
        // A check's imported names, which the module's top level binds first.
        let mut imported = Vec::new();
        // The imports of a host's functions (`host`), whatever the compile.
        let mut host_decls = Vec::new();
        for item in &module.body {
            match item {
                // An ambient module of a bridge is data (`host::ambient`), erased as any `declare`.
                ModuleItem::Stmt(s) if host::is_host_module(s) => {}
                ModuleItem::Stmt(s) => stmts.push(s.clone()),
                ModuleItem::ModuleDecl(ModuleDecl::Import(i)) if host::host_bridge(&i.src).is_some() => host_decls.push(i),
                ModuleItem::ModuleDecl(d) if imports.is_some() => module_decl(d, &mut stmts, &mut imported),
                ModuleItem::ModuleDecl(d) => return Err(c.err(d.span(), "import / export is not supported yet")),
            }
        }
        // What is declared of the host's functions: the bundler's, else the source's own.
        let mut declared = host::ambient(c, module)?;
        for (bridge, fns) in &host.functions {
            declared.functions.entry(bridge.clone()).or_default().extend(fns.iter().map(|(k, v)| (k.clone(), v.clone())));
        }
        declared.levels.extend(host.levels.iter().map(|(k, v)| (k.clone(), *v)));

        let stmts = wrapper::unwrapped(stmts);
        c.prepare_structs(&stmts);
        c.prepare_inline(&stmts);

        let mut main = FnCtx::new("<main>", FnKind::Main, module.span);
        main.scopes.push(Vec::new());
        for g in globals {
            let b = Binding::Slot(c.slots.len());
            main.scopes[0].push(Local { name: g.to_string(), b, ty: Ty::Dyn, ready: true, kind: Kind::Global, from: None, pred: Default::default(), inf: Default::default(), class_of: None });
            c.slots.push(g.to_string());
        }
        main.captured = Captures::of(&[], &Body::Block(&stmts));
        c.fns.push(main);
        c.declare_this(&Body::Block(&[]), module.span)?;
        c.host_imports(&host_decls, &declared)?;
        // An imported binding is a constant of the module's, a typed function one with its signature.
        for id in &imported {
            let name = id.sym.as_str();
            match imports.and_then(|i| i.get(name)) {
                Some(sig) => {
                    if let Binding::Slot(slot) = c.declare(name, Ty::Dyn, Kind::Function, true, id.span)? {
                        c.sigs.insert(slot, Sig::of_import(sig));
                    }
                }
                None => {
                    c.declare(name, Ty::Dyn, Kind::Const, false, id.span)?;
                    c.set_ready(name);
                }
            }
        }
        c.infer_locals(&Body::Block(&stmts))?;
        c.body(&stmts)?;
        let s = &c.structs;
        c.table.made = table::Made {
            structs: s.compiled,
            predicted: s.taken.len(),
            reads: s.reads,
            writes: s.writes,
            folded: s.folded,
            synthetic: s.synthetic,
            synthetic_lone: s.synthetic_lone,
            hinted: s.hinted.len(),
            dense_stores: s.dense_stores,
            elem_reads: s.elem_reads,
            elem_writes: s.elem_writes,
            member_reads: s.member_reads,
            inferred: s.inferred,
            conv_reads: s.conv_reads,
            regions: s.regions,
        };
        if c.table.mode == Mode::Checking || !c.table.errors.is_empty() {
            return Ok(None);
        }
        let main = c.finish_fn(module.span)?;
        c.fix_new_structs()?;
        c.fix_inline_guards();
        let slot_types = (0..c.slots.len()).map(|s| c.slot_types.get(&s).copied().unwrap_or(tsundere_core::SlotTy::Dyn)).collect();
        // The debug information, now that the sources are all known.
        let sources: std::sync::Arc<[Source]> = core::mem::take(&mut c.locator.sources).into();
        let slots = core::mem::take(&mut c.slots);
        let protos = core::mem::take(&mut c.protos)
            .into_iter()
            .zip(core::mem::take(&mut c.debug))
            .map(|(p, (start, positions))| {
                let real = names.and_then(|n| if start.is_dummy() { None } else { n.get(&start).cloned() });
                p.with_positions(sources.clone(), positions).with_real_name(real)
            })
            .collect();
        let imports = c.take_imports();
        // SAFETY: the protos were compiled together for these slots, whose first names are the
        // globals; `main` is the top-level function's index.
        Ok(Some(unsafe { Module::new(protos, main, slots, slot_types) }.with_imports(imports)))
    }
}

/// A check's module declaration (`check`): what it binds is the module's. An import's names go
/// to `imported`; an exported declaration or default is compiled as the statement it exports.
fn module_decl(d: &ModuleDecl, stmts: &mut Vec<Stmt>, imported: &mut Vec<Ident>) {
    match d {
        ModuleDecl::Import(i) if !i.type_only => {
            for s in &i.specifiers {
                match s {
                    ImportSpecifier::Named(n) if !n.is_type_only => imported.push(n.local.clone()),
                    ImportSpecifier::Named(_) => {}
                    ImportSpecifier::Default(d) => imported.push(d.local.clone()),
                    ImportSpecifier::Namespace(n) => imported.push(n.local.clone()),
                }
            }
        }
        ModuleDecl::ExportDecl(e) => stmts.push(Stmt::Decl(e.decl.clone())),
        ModuleDecl::ExportDefaultDecl(e) => match &e.decl {
            DefaultDecl::Fn(f) => match &f.ident {
                Some(ident) => stmts.push(Stmt::Decl(Decl::Fn(FnDecl { ident: ident.clone(), declare: false, function: f.function.clone() }))),
                None => stmts.push(Stmt::Expr(ExprStmt { span: e.span, expr: Box::new(Expr::Fn(f.clone())) })),
            },
            DefaultDecl::Class(c) => match &c.ident {
                Some(ident) => stmts.push(Stmt::Decl(Decl::Class(ClassDecl { ident: ident.clone(), declare: false, class: c.class.clone() }))),
                None => stmts.push(Stmt::Expr(ExprStmt { span: e.span, expr: Box::new(Expr::Class(c.clone())) })),
            },
            DefaultDecl::TsInterfaceDecl(_) => {}
        },
        ModuleDecl::ExportDefaultExpr(e) => stmts.push(Stmt::Expr(ExprStmt { span: e.span, expr: e.expr.clone() })),
        _ => {}
    }
}

impl FnCtx {
    fn new(name: &str, kind: FnKind, span: Span) -> FnCtx {
        FnCtx {
            positions: Vec::new(),
            name: name.to_string(),
            kind,
            span,
            code: Vec::new(),
            k: Vec::new(),
            kmap: HashMap::new(),
            kstr: HashMap::new(),
            kbig: HashMap::new(),
            arrays: Vec::new(),
            karr: HashMap::new(),
            scopes: Vec::new(),
            next: 1,
            max: 1,
            breaks: Vec::new(),
            continues: Vec::new(),
            labels: Vec::new(),
            tries: Vec::new(),
            handlers: Vec::new(),
            rets: Vec::new(),
            nparams: 0,
            captured: HashSet::new(),
            upvals: Vec::new(),
            ret: Ty::Dyn,
            sig: None,
            length: 0,
            rest: false,
            proven: HashMap::new(),
            flags: if kind == FnKind::Function { tsundere_core::func::CTOR } else { 0 },
            inst_slots: 0,
            class: None,
            generator: false,
            asynk: false,
            synthetic: false,
            inferred: HashMap::new(),
            stubs: Vec::new(),
            gated: false,
            struct_fixups: Vec::new(),
            hints: Vec::new(),
            reg_hint: [0; 256],
            label: 0,
            last_num: usize::MAX,
            last_elem: usize::MAX,
            inline_fixups: Vec::new(),
            inlined_words: 0,
            inlined: Vec::new(),
        }
    }

    fn is_main(&self) -> bool {
        self.kind == FnKind::Main
    }

    fn depth(&self) -> Depth {
        Depth { scopes: self.scopes.len(), breaks: self.breaks.len(), continues: self.continues.len() }
    }

    /// Cuts the stacks back to `d` (see `Depth`). The registers of the hidden scopes stay
    /// allocated: `next` does not move.
    fn hide_above(&mut self, d: Depth) -> Hidden {
        Hidden {
            scopes: self.scopes.split_off(d.scopes),
            breaks: self.breaks.split_off(d.breaks),
            continues: self.continues.split_off(d.continues),
        }
    }

    fn unhide(&mut self, h: Hidden) {
        self.scopes.extend(h.scopes);
        self.breaks.extend(h.breaks);
        self.continues.extend(h.continues);
    }
}

impl Compiler {
    fn f(&mut self) -> &mut FnCtx {
        self.fns.last_mut().unwrap()
    }

    /// An error at `span`, as `<file>:<line>:<column>: <what>`; at the function's start when the
    /// span is a dummy (a node a bundler made), with no place when that is one too.
    fn err(&self, span: Span, msg: &str) -> String {
        let at = [Some(span.lo), self.fns.last().map(|f| f.span.lo)].into_iter().flatten().find(|lo| file_of(&self.cm, *lo).is_some());
        match at {
            Some(lo) => {
                let loc = self.cm.lookup_char_pos(lo);
                format!("{}:{}:{}: {msg}", loc.file.name, loc.line, loc.col_display + 1)
            }
            None => msg.to_string(),
        }
    }

    // -----------------------------------------------------------------------------------------
    // Operand fields (see the module header): one helper per field kind.

    /// The function being compiled is past a limit of the bytecode.
    fn too_large(&self, what: &str) -> String {
        let f = self.fns.last().unwrap();
        self.err(f.span, &format!("function too large: {what}"))
    }

    /// An 8-bit field (`A` / `B` / `C`) holding `v`.
    fn field8(&self, v: usize, what: &str) -> R<u32> {
        if v > u8::MAX as usize {
            return Err(self.too_large(what));
        }
        Ok(v as u32)
    }

    /// The 16-bit `Bx` field holding `v`: a constant, a module slot, a proto.
    fn bx(&self, v: usize, what: &str) -> R<u32> {
        if v > u16::MAX as usize {
            return Err(self.too_large(what));
        }
        Ok(v as u32)
    }

    /// The signed 24-bit offset of `Jmp`.
    fn sj(&self, off: isize) -> R<i32> {
        if !(-(1 << 23)..(1 << 23)).contains(&off) {
            return Err(self.too_large("a jump past 2^23 instructions"));
        }
        Ok(off as i32)
    }

    /// The signed 32-bit offset in the AUX word of a conditional jump.
    fn aux(&self, off: isize) -> R<u32> {
        match i32::try_from(off) {
            Ok(o) => Ok(o as u32),
            Err(_) => Err(self.too_large("a jump past 2^31 instructions")),
        }
    }

    // -----------------------------------------------------------------------------------------

    /// `R[dst] = R[src] + 1` / `- 1` on a dynamic value (`op` is `AddI` / `SubI`): `Incr`, which
    /// converts with ToNumeric, as `+` does not (`"5"++` is 6), and steps a BigInt by 1n, which
    /// `+ 1` meets with a TypeError. Its C is `SubI`'s: `x - (-1)` for `++`.
    fn incr(&mut self, op: Op, dst: usize, src: usize) {
        let step: i32 = if op == Op::AddI { -1 } else { 1 };
        self.emit(enc_abc(Op::Incr, dst as u32, src as u32, step as u8 as u32));
    }

    /// `R[dst] = ` the BigInt literal `b` (a constant, one per value in a function).
    fn bigint_lit(&mut self, b: &BigInt, dst: usize) -> R<()> {
        let text = b.value.to_string();
        let f = self.f();
        let k = match f.kbig.get(&text) {
            Some(&k) => k,
            None => {
                let Some(v) = tsundere_core::build::bigint(&text) else {
                    return Err(self.err(b.span, "BigInt literal past the engine's limit of 2^20 bits"));
                };
                let f = self.f();
                f.k.push(v);
                f.kbig.insert(text, f.k.len() - 1);
                f.k.len() - 1
            }
        };
        self.load_k(dst, k)
    }

    fn emit(&mut self, w: u32) -> usize {
        use tsundere_core::opcode::{a, b, c, decode};
        let f = self.f();
        f.code.push(w);
        let pos = f.code.len() - 1;
        // An instruction takes the declared kind of the value it works on with it: an element's
        // the kind of array of its receiver's register, `GetLenW`'s its receiver's (a `GetProp` of
        // `length` too: `get_prop`), a sum's or a relational compare's a string's when an operand's
        // register holds one. (A word that is no instruction, an instruction's second one, may
        // read as one here: its place is no instruction's, and nothing looks a kind up there.)
        let h = &f.reg_hint;
        let string = |r: usize| if h[r] == 13 { 13 } else { 0 };
        let kind = match decode(w & 0xff) {
            Some(Op::GetElem | Op::GetElemI | Op::GetNumF | Op::GetNumFI | Op::GetNumW | Op::GetNumWI) if h[b(w)] != 13 => h[b(w)],
            Some(Op::SetElem | Op::SetNumF | Op::SetNumW) if h[a(w)] != 13 => h[a(w)],
            Some(Op::GetLenW) => h[b(w)],
            Some(Op::Add) => string(b(w)).max(string(c(w))),
            Some(Op::AddK | Op::AddI) => string(b(w)),
            Some(Op::JLt | Op::JLe | Op::JNLt | Op::JNLe) => string(a(w)).max(string(b(w))),
            Some(Op::JLtK | Op::JLeK | Op::JGtK | Op::JGeK | Op::JNLtK | Op::JNLeK | Op::JNGtK | Op::JNGeK) => string(a(w)),
            _ => 0,
        };
        if kind != 0 {
            f.hints.push((pos, kind));
        }
        pos
    }

    fn here(&mut self) -> usize {
        let f = self.f();
        f.label = f.code.len();
        f.code.len()
    }

    fn mark(&mut self) -> usize {
        self.f().next
    }

    fn release(&mut self, mark: usize) {
        self.f().next = mark;
    }

    /// `n` consecutive registers at the top.
    fn alloc(&mut self, n: usize, span: Span) -> R<usize> {
        let f = self.f();
        let r = f.next;
        f.next += n;
        if f.next > 250 {
            return Err(self.err(span, "function needs more than 250 registers"));
        }
        f.reg_hint[r..r + n].fill(0);
        f.max = f.max.max(f.next);
        Ok(r)
    }

    fn kidx(&mut self, v: Value) -> usize {
        let f = self.f();
        if let Some(&i) = f.kmap.get(&v.bits()) {
            return i;
        }
        f.k.push(v);
        f.kmap.insert(v.bits(), f.k.len() - 1);
        f.k.len() - 1
    }

    /// The index of the array template with these values (`NewArrK`'s operand).
    fn array_template(&mut self, values: Vec<Value>) -> R<u32> {
        let f = self.f();
        let bits: Vec<u64> = values.iter().map(|v| v.bits()).collect();
        let i = match f.karr.get(&bits) {
            Some(&i) => i,
            None => {
                f.arrays.push(values.into_boxed_slice());
                f.karr.insert(bits, f.arrays.len() - 1);
                f.arrays.len() - 1
            }
        };
        self.bx(i, "more than 65536 array literals of constants")
    }

    /// The constant's index when it fits an 8-bit operand.
    fn kidx8(&mut self, n: f64) -> Option<usize> {
        self.kidx8v(Value::literal(n))
    }

    fn kidx8v(&mut self, v: Value) -> Option<usize> {
        let f = self.f();
        if f.kmap.contains_key(&v.bits()) || f.k.len() < 256 {
            let i = self.kidx(v);
            if i < 256 {
                return Some(i);
            }
        }
        None
    }

    fn load_num(&mut self, dst: usize, n: f64) -> R<()> {
        self.load_val(dst, Value::literal(n))
    }

    fn load_val(&mut self, dst: usize, v: Value) -> R<()> {
        if v.is_int() && (v.as_int() as i16) as i32 == v.as_int() {
            self.emit(enc_abx(Op::LoadI, dst as u32, v.as_int() as u16 as u32));
        } else {
            let k = self.kidx(v);
            self.load_k(dst, k)?;
        }
        Ok(())
    }

    /// `R[dst] = K[k]`.
    fn load_k(&mut self, dst: usize, k: usize) -> R<()> {
        let k = self.bx(k, "more than 65536 constants")?;
        self.emit(enc_abx(Op::LoadK, dst as u32, k));
        Ok(())
    }

    /// `R[dst] = ` a new closure of the proto `proto`.
    fn closure(&mut self, dst: usize, proto: usize) -> R<()> {
        let p = self.bx(proto, "more than 65536 functions in the module")?;
        self.emit(enc_abx(Op::Closure, dst as u32, p));
        Ok(())
    }

    fn mov(&mut self, dst: usize, src: usize) {
        if dst != src {
            self.emit(enc_abc(Op::Move, dst as u32, src as u32, 0));
        }
    }

    fn jmp(&mut self) -> Patch {
        Patch::Jmp(self.emit(enc_j(Op::Jmp, 0)))
    }

    fn patch(&mut self, p: Patch, target: usize) -> R<()> {
        match p {
            Patch::Aux(pos) => {
                let off = self.aux(target as isize - (pos as isize + 2))?;
                self.f().code[pos + 1] = off;
            }
            Patch::Jmp(pos) => {
                let off = self.sj(target as isize - (pos as isize + 1))?;
                self.f().code[pos] = enc_j(Op::Jmp, off);
            }
            Patch::Field(pos) => {
                let len = tsundere_core::opcode::len(Op::GetFieldF);
                let off = self.aux(target as isize - (pos + len) as isize)?;
                self.f().code[pos + len - 1] = off;
            }
            Patch::Struct(pos) => {
                let len = tsundere_core::opcode::len(Op::NewStruct);
                let off = self.aux(target as isize - (pos + len) as isize)?;
                self.f().code[pos + len - 1] = off;
            }
            Patch::Guard(pos) => {
                let len = tsundere_core::opcode::len(tsundere_core::opcode::op_of(self.f().code[pos]));
                let off = self.aux(target as isize - (pos + len) as isize)?;
                self.f().code[pos + len - 1] = off;
            }
        }
        Ok(())
    }

    fn patch_all(&mut self, ps: Vec<Patch>, target: usize) -> R<()> {
        for p in ps {
            self.patch(p, target)?;
        }
        Ok(())
    }

    /// `throw new ReferenceError("Cannot access 'name' before initialization")`: a read or write
    /// of a binding before its declaration has run (`scope`, "The temporal dead zone"). The
    /// constructor is the global's slot, whatever shadows the name.
    fn throw_tdz(&mut self, name: &str, span: Span) -> R<()> {
        self.throw_new("ReferenceError", &format!("Cannot access '{name}' before initialization"), span)
    }

    /// `throw new <error>(msg)`, `error` one of the realm's constructors: the global's slot,
    /// whatever shadows the name.
    fn throw_new(&mut self, error: &str, msg: &str, span: Span) -> R<()> {
        // The globals are the first slots, so the first slot of that name is the global.
        let Some(slot) = self.slots.iter().position(|n| n == error) else {
            return Err(self.err(span, &format!("the realm has no `{error}` to report an error with")));
        };
        let m = self.mark();
        let save = self.alloc(1, span)?;
        let w = self.alloc(5, span)?;
        self.load_var(w, scope::Resolved::Slot(slot))?;
        let msg: Vec<u16> = msg.encode_utf16().collect();
        self.load_str(w + 4, &msg)?;
        self.construct_self(w, 1, save);
        self.emit(enc_abc(Op::Throw, save as u32, 0, 0));
        self.release(m);
        Ok(())
    }
}
