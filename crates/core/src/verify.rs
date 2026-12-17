//! The bytecode verifier: proves, before a module runs, what the interpreter assumes of its
//! bytecode, so that no module it accepts makes the interpreter read or write memory it should
//! not. `verify(&module)` is safe to call on any module; `TSUN_VERIFY=1` makes `Vm::run_module`
//! (and every host evaluation) verify each module first, and `tsun-dev verify <file>` compiles and
//! verifies. Where a property is hard to prove exactly the verifier rejects: it is conservative,
//! and the compiler's own output is what it must accept (the test net runs every case with it).
//!
//! The contract below is every assumption a handler makes about its instruction, derived from
//! the handlers (`interp/`), with how the verifier establishes it. "Proved" means the verifier
//! rejects every module that breaks it; "tested" means the interpreter tests it at run time
//! (the verifier cannot know it from the bytecode); "trusted" is what nobody checks: the
//! residual risk, each with the change that would make it provable.
//!
//! # Structure (`structure.rs`, every instruction, reachable or not)
//!
//! - Every opcode byte is an opcode; every instruction is whole (its AUX and cache words inside
//!   the code); the code is not empty (a call enters at word 0) and shorter than 2^31 words.
//!   `opcode::op_of_unchecked`, the dispatchers, `opcode::len` in `literals_in_realm` and
//!   `forget_shapes` (which walk every function from word 0). Proved.
//! - No `Halt`, `GetterEnd` or `SetterEnd` in a function: they belong to the VM's own code
//!   (`host_code`, `ACCESSOR_RET`) and read a pseudo-frame's or an accessor frame's slots.
//!   Proved.
//! - Every property instruction is in its generic form with an empty cache: the cached forms
//!   (`GetPropOwn` ... `SetPropPoly`) trust the shape, the slot address and the epoch in their
//!   words, and `GetPriv` / `SetPriv` / `CheckPriv` the shape in theirs (`private::cached`), and
//!   `GuardGetter` (an inlined getter's guard) its shape, slot address and epoch
//!   (`guards::guard_getter`). Proved: at load the opcode is `GetProp` / `SetProp` with C = 0 and
//!   the cache words 0, and the private caches and the guard's 0. The interpreter fills a cache
//!   only from what it proved.
//! - Every jump (`Jmp`'s 24 bits, a conditional jump's AUX word, a guard's last word: a typed
//!   field's miss, `NewStruct`'s, an inlined body's) lands on an instruction of the function. `branch`,
//!   `op_jmp`, `guards::go`. Proved.
//! - Every handler covers a run of whole instructions (`start < end <= len`, both on
//!   instruction boundaries), continues at an instruction, and puts the exception in a register
//!   of the frame. `throw::unwind`. Proved. Their order is the unwinder's: the first entry that
//!   covers an instruction is the one its exception goes to, and that is the edge the dataflow
//!   follows (any order is memory-safe).
//! - A field the opcode does not use is 0 (`opcode::Field::No`). Proved (not an assumption of a
//!   handler; it keeps the encoding canonical).
//!
//! # Bounds (`structure.rs`)
//!
//! - Every register operand is below `nregs`; so is every register range an opcode reads or
//!   writes: `NewObj` / `NewArr` / `StrCat`'s B..B+C, `ObjRest`'s B..B+1+C, a call window
//!   A..A+4+B (`Call`, `CallM`, `New`) or A..A+5 (`CallSpread`, `NewSpread`), an iterator's two
//!   registers, a `for..in`'s three, `ResumeRaw`'s two, `Class`'s A and A+1, `Yield`'s and
//!   `GenStart`'s live count (at most `nregs`), a key register in a key word. `reg`, `set`,
//!   `Js::frame` (which runs nested JS from `base + nregs`, so a register past it would be
//!   clobbered by it), `enter`'s stack check (which covers `nregs` only). Proved (single
//!   registers in `structure.rs`, ranges in `flow.rs`).
//! - `Ret`'s and `RetUndef`'s B, the registers it releases, is `nregs`: fewer would leave values
//!   the next frame does not expect, more would release past the frame. Proved. A loaded
//!   function's returns may release fewer: past the last register the dataflow below finds may
//!   hold a heap value the frame owns (`release_ends`, `Proto::set_release_end`), which the
//!   loader writes into the B of its loaded code.
//! - Every constant index is below the constants' count, every module slot below the slots',
//!   every function index below the functions' (a `Closure`'s, `NewStruct`'s constructor, an
//!   inlined body's guard's function), every captured-variable index below the closure's captured
//!   variables, every array template's below the function's templates. `s.k.add`,
//!   `module_slots`, `make_closure`, `upcell`, `op_newarrk`, `guards::module_fn`. Proved.
//! - A constant is a number, one of the four primitives `LoadPrim` makes, or a string: no
//!   object, cell, symbol, raw pointer or VM pattern (`EXCEPTION`, a hole). Proved; a string's
//!   pointer is trusted (below). The typed opcodes' constants are a double (`..KF`) or an int32
//!   (`..KW`): proved in `flow.rs`.
//! - An array template's values are a constant's but no string: `NewArrK` copies them into the
//!   new array without a count, so a heap value there would be released by an array that never
//!   counted it; and fewer than 2^32 - 1 of them (`new_array`'s bound). Proved.
//! - Every atom in an AUX word (a property name, `GetGlobal`'s, a message's name) names one
//!   (`rt::atom_name` and `atom_wtf8` index the table with it). Proved against the runtime's
//!   table.
//! - `NewObj`'s shape is one the compiler made for an object literal (`rt::literal_shape`: a
//!   tree shape with no prototype and plain data keys, never freed), with one of the C values it
//!   moves in for each key, in its inline slots (`op_newobj` writes C slots; an object releases
//!   its keys'). `op_newobj`, `literals_in_realm`. Proved against the runtime's registry of
//!   literal shapes. A typed literal's shape (`kinds`: docs/objects.md, "Literal layouts") takes
//!   for each number's slot a value of that kind, a double for `F64`, an int32 for `I32`: the
//!   typed field instructions read the slots untested. Proved in `flow.rs`, as a typed operand.
//! - The header: `nregs >= 1 + nparams` (a call fills or gathers parameters inside the frame:
//!   `fill_missing`, `pack_rest`, `spread_params`), a rest parameter has a parameter to be,
//!   at most 255 captured variables, known flags in consistent combinations, a signature of
//!   `nparams` types on a function that is no generator, class or rest function. Proved.
//!
//! # Registers: initialisation and kinds (`flow.rs`, a forward dataflow)
//!
//! A register's kind (`kind.rs`) is followed along every edge the interpreter takes: fall-through,
//! jumps, an exception into the first handler that covers the instruction (with the state the
//! instruction can raise in: a call's frame popped, a register an opcode writes before it
//! raises), the resumption after `GenStart` / `AsyncStart` / `Yield`. At function entry `this`
//! and the parameters hold values, every other register whatever an earlier frame left there.
//!
//! - A register is written before it is read, on every path: a register a call clobbered or a
//!   suspension did not keep is unwritten again. "A register always holds a valid value"
//!   (`interp/mod.rs`) is true of the registers bytecode reads, never of a stale slot. Proved.
//! - A register read as a value holds one a program may see: never a cell, an iterator's state
//!   (`GENERATOR` is a VM pattern), a `for..in`'s keys (which `ForInNext` increfs without a test:
//!   a program that held the array could put a number in it), a call window's link (a raw
//!   pointer: an address a program would see) or a typed function. Proved.
//! - A register read as a cell holds one on every path: `GetCell`, `SetCell`, `DerivedRet` with
//!   C = 1, a closure's capture. (The interpreter keeps a cell register's variable in the register
//!   itself until a closure captures it, `new_closure` then moving it into a cell there, and the
//!   cell opcodes test which of the two the register holds: `interp::base`, "Captured
//!   variables". What this proves is that the register is the variable's: `NewCell` made it, or
//!   it is a copy of one that was.) What a cell holds has
//!   a kind too, for good: `NewCell`'s B declares it (any value, an `f64`, an `i32`: the cell is
//!   made holding undefined or a zero of its type) and every write keeps it. A closure's
//!   captured cells hold, in the closure's function, what they held where the closure was made:
//!   learned from its `Closure` instructions (every one must agree), so a function is verified
//!   after the functions that make it. Proved. (A cell's kind is a declaration: the bytecode
//!   before B said it did not say it, and inferring it would mean following every write to the
//!   variable through every function that captures it.)
//! - The typed opcodes read raw doubles and int32s: an `..F` operand holds a double on every
//!   path (an object's bits through `addsd` come out as the same pointer: a forged reference),
//!   a `..W` operand an int32. The kinds are re-derived from the bytecode: a double or an int32
//!   comes from a typed opcode, a typed constant, a gate (`ToF64`, `ToI32`), a cell or captured
//!   variable that holds one, a typed module slot, a typed function's parameter or result. Proved.
//! - A typed function (`Proto::sig`) is called only with exactly its parameters, each of its type,
//!   and returns its type on every path: its closure is no value (only `SetMod` into the slot of
//!   its type `SlotTy::Fn`, a `Move`, the callee of `Call` / `CallM`; never `LoadCallee` inside
//!   it), so every call of it is one of those, checked; `CallT` reads its callee from a slot of
//!   type `SlotTy::Fn` itself (a slot of another type is refused) and is checked as that `GetMod`
//!   and its `Call`. Proved.
//! - An import's slot (`SlotTy::Host(i)`, `imports.rs`) holds what the link put there, the host's
//!   function or undefined: no `SetMod` writes it, and each import is the type of exactly one slot.
//!   `CallI` reads its callee from such a slot itself (another slot is refused), and is checked
//!   against the import's declared signature, which must be a typed call's
//!   (`ImportSig::typed`): its mode word says that signature's arguments and its result's
//!   representation (or any value), each argument holds the representation its type says (a
//!   double, an int32, a value), and the result has the mode's. The table itself is one a compiler makes (`Imports::check`). Proved; that the host's
//!   function has that signature is the link's (`imports::matches`), and a host that breaks its
//!   own (a C function returning no number) is tested at run time (`calls::calli_result`).
//! - `NewObj` / `NewArr` move their values out (the registers hold undefined after).
//! - An iterator's two registers are the pair `IterInit` made: an array with an int32 position
//!   is the only pair `step` reads as an `Array` (and `IterNextPair`, which steps it as
//!   `IterNext` does, then writes its two registers only after the step and the value's taking
//!   apart, so a raise leaves them as they were). Only `IterInit` makes either kind, a copy of
//!   the first register is a plain value and the second is never read, so the pair stays whole.
//!   `ForInNext`'s three registers are the `ForIn` they came from. `ArrPush` / `ArrSpread` /
//!   `CallSpread` / `NewSpread`'s array is a `NewArr`, `NewArrK` or `IterRest` result (read as
//!   `Array` untested). `CopyProps` defines on a `NewObj` result. `Class` makes a class of the closure
//!   `Closure` just made of a class constructor (it changes its shape and its `Proto`). Proved.
//!
//! # Frames (`flow.rs`)
//!
//! - A call window's callee slot is the result after the call; its two links and everything
//!   above the window are clobbered by the call (the callee's frame, a native's nested runs
//!   from `Vm::native.top`): nothing above A is read before it is written again. That is the
//!   frame rule "everything above a call window is dead" (docs/interpreter.md, "Frames") as a
//!   property of the caller. Proved. `New`'s object register is below its window, and written
//!   on every path (`calls::construct`; a
//!   native or bound constructor's path did not write it before the verifier).
//! - `Yield`, `Resume` and `ResumeRaw` run only in a frame a generator resumed (`running` reads
//!   the generator from the pseudo-frame's link): after `GenStart` / `AsyncStart`, which run
//!   once, in the frame a call entered, of a generator / async function. Proved (the frame's
//!   mode is part of the state). After a suspension only the live registers are there again.
//! - An accessor's frame and a slow path's nested JS run above the caller's `nregs`; the
//!   property instruction's result is its own register: nothing to prove beyond the bounds.
//!
//! # Module (`verify`)
//!
//! - `main` is a function of the module, with no captured variables (`eval_module` makes its
//!   closure with no frame) and no generator or class flags. Proved.
//! - A slot type `Fn(f)` names a typed function of the module; typed slots start as a zero of
//!   their type (`Vm::eval_module`) and return to it when their context is freed. A slot type
//!   `Host(i)` names an import of the table, each import exactly one slot's. The first
//!   slots are the realm's globals, by name, and untyped (`realm::check_globals`): proved when a
//!   VM exists (the realm says which they are); a module verified with none (a file written with
//!   no VM) is checked when it is loaded (`eval_module` refuses it with the reason).
//!
//! # Tested at run time (the information is not in the bytecode)
//!
//! - `New`'s new target (R[A + 3]) is a constructor: `new F()` copies the callee there
//!   (`NewSelf`), and a native constructor takes its instance's prototype from it as from an
//!   object (`func::native_instance`). A register's being a copy of another is no kind:
//!   `construct` tests it, one compare when it is the callee (the fuzzer found this one: see
//!   docs/bytecode.md, "The fuzzer").
//! - `NewStruct`'s callee is a closure of the constructor it names (`calls::new_struct` compares
//!   the closure's proto, else it misses), and a number field's argument a number; the class's
//!   instance shape, the layout of exactly the class's own fields (`Proto::inst_whole`,
//!   proved of the shape when the constructor's cache is filled: `structs::is_layout_of`), under
//!   the proofs `new` keeps its cache by (the closure's `prototype`, the prototype epoch), else it
//!   misses. Its words are proved (`structure.rs`): the constructor a base class's of a layout
//!   of at most sixteen fields with the values of its fields
//!   (`Proto::layout_values`: one for each, no heap value, a number's field's a number of its
//!   kind: `header`; a placeholder for a field the compiler gives a string as an argument, which
//!   only the program's result depends on), each field's argument inside the window and no argument taken twice (a
//!   reference's count moves into its field), only a reference field making an array dense; its
//!   window like `NewSelf`'s, and spent after it as after a call (`flow.rs`). `InitFields` (a
//!   base class's fields defined at once, `classes::init_fields`) is only in such a class's
//!   constructor, and writes the values only into an object of the constructor's cached instance
//!   shape that is the layout of exactly its fields (`Proto::inst_whole`).
//! - A typed field instruction's slot (`GetFieldF` ... `GetFieldNW`: C, any byte; `GetElemFN`,
//!   `GetElemFNI`: the low byte of the last word): the cache, not the bytecode, says it. Only the proof of a receiver's shape writes C, with the shape
//!   (`interp/fields.rs`, `structs::slot_of`: an inline slot of that name and kind), and a hit
//!   reads C only for the shape it was written with: a file's caches are empty (`structure.rs`),
//!   and freed shapes empty them (`Vm::forget_shapes`). Compiled code's field groups read the C
//!   the function had when it was compiled, and prove each slot with the shape
//!   (`structs::is_field`) before any read.
//! - An inlined body's guard (`interp/guards.rs`): `GuardFn`'s R[A] (any value) is a closure of
//!   the function it names (its `Proto` compared with the module's), `GuardGetter`'s R[A] an
//!   ordinary object whose property is an accessor whose getter is one, where it jumps to the
//!   body; anything else goes on to the call or the read as written, with nothing done. What the body after it reads is the caller's code like any other
//!   (its registers proved here), so a guard that passes for a closure of another function makes
//!   a wrong program, never an unsafe one.
//! - `DefProp`'s receiver is an object: a class's fields are defined on `this` in `%init`, which
//!   gets it from its caller (`define::def_prop`); so is `DefPriv`'s (`private::def_priv`: a
//!   TypeError otherwise).
//! - `GetSuper`'s and `SuperBase`'s home object is an object, and so is the base `GetRecv` and
//!   `SetRecv` are given: they come from a binding of the class or the object literal (a cell).
//! - A private name (`GetPriv`, `SetPriv`, `CheckPriv`, `DefPriv`, `HasPriv`) is a symbol no
//!   program can spell, and a member found by one is a data property: names live in bindings of
//!   their class (cells, module slots). `private::private_key`.
//!
//! # Trusted (the residual risk)
//!
//! - A string constant's pointer is a live string the `Proto` owns (`Proto::new`'s contract):
//!   constants are values, not data. The bytecode file (`bytecode`) gives them as data (the
//!   units) and its reader makes the cells: nothing of this is left to a file.
//! - Atoms and `NewObj`'s shape are this process's: the verifier checks them against the
//!   runtime's tables, which is sound in the process that compiled the module. The bytecode
//!   file names atoms and literal shapes through tables of its own (texts, key lists) that the
//!   reader interns and builds.
//! - `AddIW` / `SubIW`, a loop counter's step the compiler proved: an overflow is a RangeError at
//!   the step (`interp/typed.rs`); the verifier does not redo the range proof (no memory is at
//!   stake).

mod flow;
mod kind;
mod structure;

use crate::func::{ASYNC, CLASS, GENERATOR};
use crate::vm::{Module, Proto, SlotTy};
use kind::Content;

/// Why a module was rejected: the function (its index and name), the instruction (its word
/// index, if the reason is one instruction's), and what is wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifyError {
    pub function: Option<usize>,
    pub name: String,
    pub pc: Option<usize>,
    pub what: String,
}

impl core::fmt::Display for VerifyError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match (self.function, self.pc) {
            (Some(i), Some(pc)) => write!(f, "fn#{i} {} at {pc}: {}", self.name, self.what),
            (Some(i), None) => write!(f, "fn#{i} {}: {}", self.name, self.what),
            (None, _) => write!(f, "module: {}", self.what),
        }
    }
}

impl std::error::Error for VerifyError {}

/// A failure inside one function: the instruction and what is wrong.
struct Fail {
    pc: Option<usize>,
    what: String,
}

fn fail(pc: Option<usize>, what: String) -> Fail {
    Fail { pc, what }
}

/// What every function's verification reads of the module.
struct ModuleInfo<'a> {
    protos: &'a [Proto],
    slots: usize,
    slot_types: &'a [SlotTy],
    /// The host functions the module imports (`imports.rs`).
    imports: &'a crate::imports::Imports,
    /// The runtime's atom count when verification started (atoms are never freed).
    atoms: u32,
}

/// Whether `TSUN_VERIFY=1` is set (read once).
pub(crate) fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("TSUN_VERIFY").is_ok_and(|v| v == "1"))
}

/// Proves that the interpreter can run `module` without reading or writing memory it should
/// not (the module comment lists what that takes), or says what it cannot prove.
pub fn verify(module: &Module) -> Result<(), VerifyError> {
    walk(module).map(|_| ())
}

/// The registers a return of each function of `module` releases, from R0 (`Proto::release_end`):
/// one past the last register that may hold a heap value the frame owns, as the dataflow proves it
/// (`flow::run`: a register no reachable instruction leaves with a kind that may be a heap value
/// never holds one this frame wrote; `this` and an untyped parameter do, from the entry). What a
/// register past it holds is a number, or what an earlier frame left there, which is that frame's
/// to release: its own register, below its own bound. `nregs`, every register, for a function the
/// dataflow did not reach, a module it rejects, and a generator's or an async function's frame (a
/// suspension moves its first registers into the generator whatever they hold, and a resumption
/// moves them back: what an earlier frame left there becomes the frame's). A call that passes more
/// arguments than the function has parameters raises the bound over them
/// (`interp::calls::extra_args`).
///
/// Run when a module is loaded (`Vm::load`), and only for a module with typed code (`typed_code`):
/// in untyped code nearly every register may hold any value. The bound costs the return nothing:
/// it is the count its loop already reads (`Ret`'s B).
pub(crate) fn release_ends(module: &Module) -> Vec<u8> {
    let protos = module.protos();
    let full = || protos.iter().map(|p| p.nregs).collect::<Vec<u8>>();
    if !protos.iter().any(typed_code) {
        return full();
    }
    let Ok(heap) = walk(module) else { return full() };
    protos
        .iter()
        .zip(heap)
        .map(|(p, h)| match h {
            Some(h) if p.flags & (GENERATOR | ASYNC) == 0 => h.iter().rposition(|x| *x).map_or(1, |j| j + 1) as u8,
            _ => p.nregs,
        })
        .collect()
}

/// Whether `p` has a typed signature or typed instructions: what can give a register a kind that
/// holds no heap value for good (an untyped function's numbers become any value at the first
/// generic operation).
fn typed_code(p: &Proto) -> bool {
    use crate::opcode::{Op::*, decode, len};
    if p.sig.as_ref().is_some_and(|s| s.typed()) {
        return true;
    }
    let mut pc = 0;
    while pc < p.code.len() {
        let Some(op) = decode(p.code[pc]) else { return false };
        if matches!(
            op,
            AddF | AddKF | SubF | SubKF | MulF | MulKF | DivF | DivKF | ModF | ModKF | DivW | AddIW | SubIW | BitAndW | BitOrW | BitXorW | ShlW | ShrW
                | UShrW | WToF | ToF64 | ToI32 | AddWrap | SubWrap | MulWrap | GetFieldF | GetFieldW | GetFieldNF | GetFieldNW | GetPropN | GetElemF
                | GetElemW | GetTypedF | GetTypedW | GetNumF | GetNumFI | GetNumW | GetNumWI | GetLenW | GetNumsF | MathNF | GetElemFN | GetElemFNI
        ) {
            return true;
        }
        pc += len(op);
    }
    false
}

/// The module's walk: every function's structure, then the dataflow from `main` to the functions
/// it makes closures of; for each function, the registers that may hold a heap value
/// (`flow::run`), or `None` for one the dataflow did not reach.
fn walk(module: &Module) -> Result<Vec<Option<Vec<bool>>>, VerifyError> {
    // The atom table and the literal shapes are the runtime's.
    let _rt = crate::rt::lock();
    let protos = module.protos();
    let module_err = |what: String| VerifyError { function: None, name: String::new(), pc: None, what };
    let fn_err = |i: usize, f: Fail| VerifyError { function: Some(i), name: protos[i].name.clone(), pc: f.pc, what: f.what };
    let main = module.main();
    if main >= protos.len() {
        return Err(module_err(format!("main is function {main} of {}", protos.len())));
    }
    if module.slot_types().len() != module.slots().len() {
        return Err(module_err("a slot without a type".into()));
    }
    // The globals' slots, when a VM exists to say which they are.
    if let Some(realm) = crate::realm::current() {
        crate::realm::check_globals(realm, module.slots(), module.slot_types()).map_err(module_err)?;
    }
    let imports = module.imports();
    imports.check().map_err(|e| module_err(format!("the import table: {e}")))?;
    let info = ModuleInfo { protos, slots: module.slots().len(), slot_types: module.slot_types(), imports, atoms: crate::rt::atom_count() };
    let mut import_slots = vec![0usize; imports.functions.len()];
    for (s, t) in module.slot_types().iter().enumerate() {
        if let SlotTy::Fn(f) = *t
            && !protos.get(f as usize).and_then(|p| p.sig.as_ref()).is_some_and(|sig| sig.typed())
        {
            return Err(module_err(format!("slot {s} holds fn#{f}, which is no typed function of the module")));
        }
        if let SlotTy::Host(f) = *t {
            match import_slots.get_mut(f as usize) {
                Some(n) => *n += 1,
                None => return Err(module_err(format!("slot {s} holds import {f}, past the module's {} imports", imports.functions.len()))),
            }
        }
    }
    // Each import is one slot's: the link fills it, the calls read it.
    if let Some(f) = import_slots.iter().position(|n| *n != 1) {
        return Err(module_err(format!("import {f} is the type of {} slots, not one", import_slots[f])));
    }
    let m = &protos[main];
    if !m.upvals.is_empty() || m.flags & (GENERATOR | ASYNC | CLASS) != 0 || m.sig.as_ref().is_some_and(|s| s.typed()) {
        return Err(fn_err(main, fail(None, "the main function captures variables, or is a generator, a class or typed".into())));
    }

    // Every function's structure, reachable or not.
    let mut decoded = Vec::with_capacity(protos.len());
    for (i, p) in protos.iter().enumerate() {
        decoded.push(structure::decode(&info, p).map_err(|f| fn_err(i, f))?);
    }

    // The dataflow, from `main` to the functions it makes closures of: a function's captured
    // variables are known from its makers. A function no reachable instruction makes a closure
    // of never runs, and gets no dataflow.
    let mut ups: Vec<Option<Vec<Content>>> = vec![None; protos.len()];
    let mut heap: Vec<Option<Vec<bool>>> = vec![None; protos.len()];
    ups[main] = Some(Vec::new());
    let mut work = vec![main];
    while let Some(f) = work.pop() {
        let mine = ups[f].clone().unwrap();
        let (sites, regs) = flow::run(&info, &protos[f], &decoded[f], &mine).map_err(|e| fn_err(f, e))?;
        heap[f] = Some(regs);
        for site in sites {
            match &ups[site.proto] {
                None => {
                    ups[site.proto] = Some(site.ups);
                    work.push(site.proto);
                }
                Some(known) if *known == site.ups => {}
                Some(_) => {
                    let what = format!("closures of fn#{} capture cells of different kinds", site.proto);
                    return Err(fn_err(f, fail(None, what)));
                }
            }
        }
    }
    Ok(heap)
}
