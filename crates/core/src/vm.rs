//! The VM: the register stack, the module slots, the host entry, and the nested runs of the
//! interpreter that a native function's call back into JS makes (`call_at`).

use crate::error;
use crate::interp::{self, St};
use crate::native::{NativeFn, Realm};
use crate::object::{
    CLOSURE_HEAD, Closure, Header, KIND_CLOSURE, KIND_NATIVE, KIND_OBJECT, JitEntry, Native, OBJECT_HEAD, Obj, Object,
    decref, decref_if_heap, incref, incref_if_heap, inline_slots, upvalues,
};
use crate::string::convert;
use crate::opcode::{Op, enc_abc};
use crate::realm;
use crate::rt::{self, intern, object_shape};
use crate::value::Value;
use core::sync::atomic::{AtomicBool, AtomicPtr, Ordering};

/// A compiled function.
pub struct Proto {
    /// The name it was declared with, which is its `name` property; the compiler's markers for an
    /// anonymous function (`<fn>`, `<arrow>`, `<main>`) read as "".
    pub name: String,
    pub code: Vec<u32>,
    /// The constants. A heap constant (a string) is owned: one count, released with the proto.
    pub k: Vec<Value>,
    /// The array templates: the values of an array literal of constants, which `NewArrK` copies
    /// into a new array each time it runs. Numbers and the four primitives only: no heap value,
    /// so a copy counts nothing.
    pub arrays: Vec<Box<[Value]>>,
    pub nparams: u8,
    pub nregs: u8,
    /// Its `length`: the parameters before the first one with a default or the rest.
    pub length: u8,
    /// The last parameter is a rest parameter: a call gathers the arguments from there on into
    /// an array (`interp/spread.rs`).
    pub rest: bool,
    /// What a new closure captures: (true, r) = the cell in register r of the creating frame,
    /// (false, i) = cell i of the creating closure.
    pub upvals: Vec<(bool, u8)>,
    /// The exception handlers, innermost first (see `Handler`).
    pub handlers: Vec<Handler>,
    /// Compiled code, once `JIT_COMPILE` has been asked (`jit_tried`) and produced some.
    pub(crate) jit_entry: Option<JitEntry>,
    pub(crate) jit_tried: bool,
    /// The calls the JIT waits for before it compiles the function (`JIT_WAIT`, asked when its
    /// first closure is made; 0 before), and the calls counted so far. While it waits, the
    /// function's closures have `interp::jit::lazy_entry` as their compiled code.
    #[cfg_attr(not(feature = "jit"), allow(dead_code))]
    pub(crate) jit_wait: u32,
    #[cfg_attr(not(feature = "jit"), allow(dead_code))]
    pub(crate) jit_calls: u32,
    /// `JIT_COMPILE_CALLEE` was asked for the function (`interp::jit::callee_compile`), and the
    /// code it gave: what the function's compiled callers enter (`Closure::direct`).
    #[cfg_attr(not(feature = "jit"), allow(dead_code))]
    pub(crate) jit_callee_tried: bool,
    pub(crate) jit_callee: Option<JitEntry>,
    /// The constants as a frame sees them: the module's slots and functions and the function's
    /// array templates in the three words in front (raw pointers, which read as doubles), the
    /// context the module was loaded in in the fourth (a small integer's bits: `context_of_k`),
    /// then the bits of `k` (the counts stay `k`'s). `GetMod`, `SetMod`, `Closure` and `NewArrK`
    /// resolve through the running closure's constants, so a closure of a module loaded earlier
    /// keeps reaching its own module's slots and functions; `GetGlobal` its own context's global
    /// object. Made when the module is loaded (`link`).
    pub(crate) frame_k: Vec<Value>,
    /// The registers its returns release, from R0: `nregs`, or once its module is loaded the
    /// first ones past which no register holds a heap value the frame owns, as the verifier's
    /// dataflow proves it (`verify::release_ends`; a call that passes more arguments than the
    /// function has parameters raises it to cover them, `interp::calls::extra_args`). Its returns'
    /// B says the same (`set_release_end`): what `Ret` releases, read where it always was.
    pub(crate) release_end: u8,
    /// What kind of function it is (`func::CTOR`, ...): whether `new` accepts it, what `new` does
    /// before it enters it. Set by the compiler; 0 is a function that is not a constructor.
    pub flags: u8,
    /// How many properties an instance this function constructs is expected to get (its class's
    /// fields and its own up the chain, `this.x =` in its body): the inline slots `new` gives one.
    pub inst_slots: u8,
    /// The root shape `new` gave this constructor's last instance (`func::instance_shape`): reused
    /// while the prototype is the same.
    pub(crate) inst_shape: *mut crate::rt::Shape,
    /// The shape the constructor had then and the slot of its `prototype` under it: where `new`
    /// reads the prototype to compare, without a lookup.
    pub(crate) inst_fn_shape: *const crate::rt::Shape,
    pub(crate) inst_proto_slot: u32,
    /// With `inst_shape`: what `*inst_epoch_at` must still be for it to hold. A class's layout
    /// (`func::layout_shape`) is proved under the prototype epoch (no prototype of the instance
    /// has a property of a field's name): there the word is the runtime's epoch. Any other shape
    /// depends on no epoch: there it is this field itself.
    pub(crate) inst_epoch: u32,
    pub(crate) inst_epoch_at: *const u32,
    /// With `inst_shape`: the head of the free list of the size class its instance's cell takes
    /// (null when the cell is past the size classes), and what each of its first inline slots
    /// starts as (a layout's fields: a zero of each number's kind, undefined for any other). What
    /// compiled code makes an instance with (`interp/jit`, `new` inline).
    pub(crate) inst_free: *mut *mut u8,
    pub(crate) inst_zeros: Box<[u64]>,
    /// `inst_zeros` as compiled code reads it: where it starts, how many.
    pub(crate) inst_zeros_at: *const u64,
    pub(crate) inst_nzeros: u32,
    /// With `inst_shape`: it is the layout of exactly this class's own `layout_fields`, in their
    /// order and of their kinds, every one a plain data property in an inline slot
    /// (`structs::is_layout_of`): no name left out for a property up the chain, no class above it
    /// in the chain with fields. What `NewStruct` of an ordinary class makes its instance with
    /// (`interp::calls::new_struct`), each field in the slot of its place in the list; 0 or 1, a
    /// byte compiled code reads. And what `InitFields` writes its fields' values by
    /// (`interp::classes::op_initfields`).
    pub(crate) inst_whole: u8,
    /// Where its instructions came from (`trace.rs`): the module's sources, and the positions of
    /// its statements in the order of the instructions. None without debug information (a
    /// compiler that does not say, a file without the section).
    pub(crate) sources: Option<std::sync::Arc<[crate::trace::Source]>>,
    pub(crate) positions: Vec<crate::trace::Pos>,
    /// The name a stack shows when it is not `name`: what the function was called in the source
    /// a bundler renamed it from (debug information, as the positions are).
    pub(crate) real_name: Option<Box<str>>,
    /// Its index in its module, which a stack without debug information names it by. Set when the
    /// module is loaded.
    pub(crate) index: u32,
    /// Its module's slot types (`Module::slot_types`), from when the module is loaded: what the JIT
    /// reads to know the typed function a call through a typed slot calls. Empty before.
    pub(crate) slot_types: *const [SlotTy],
    /// Its module's imports (`Module::imports`' functions), from when the module is loaded: what
    /// a `CallI` of a slot calls (`import_of`). Empty before.
    pub(crate) imports: *const [crate::imports::Import],
    /// The declared types of a typed function (docs/language.md, "Declared types"): what its typed
    /// parameters hold on entry and what it returns. None for any other function. Its closures
    /// are called only directly, through the module slot that holds it (`SlotTy::Fn`), with
    /// exactly these arguments: the verifier proves both sides of that contract.
    pub sig: Option<Sig>,
    /// A class's constructor: the public fields its body declares, in
    /// order, and what its constructor assigns, each a name and a kind (docs/objects.md, "Class
    /// layouts"): `F64` / `I32` for a field declared so (docs/language.md, "Typed fields"), `Dyn`
    /// for any other. `new` gives an instance all of them at once, those of the classes it
    /// extends first (`func::new_this`), each undefined until its initialiser runs, a number's a
    /// zero of its kind. Empty for any other function, and for a class compiled from JavaScript
    /// text.
    pub layout_fields: Box<[(u32, Ty)]>,
    /// What the source declared of the value an instruction works on, where the instruction does
    /// not say it itself: the instruction's index and a code (`hint`), sorted by index. A guess
    /// for whoever compiles the function further (docs/jit.md, "Declared kinds"): nothing in the
    /// interpreter reads it, and what reads it tests the value, so a wrong one costs speed alone.
    pub hints: Box<[(u32, u8)]>,
    /// A base class's constructor whose `new` may be made without its call (`NewStruct`,
    /// docs/language.md, "How typed code is compiled"): what each of its `layout_fields` holds
    /// once the class's field initialisers ran, every one of them a constant (a number, `true`,
    /// `false`, `null`, undefined: no heap value), a number's field as its kind holds it (a
    /// double for `F64`, an int32 for `I32`), undefined for a field without an initialiser or one
    /// only the constructor assigns. What `NewStruct` gives a field its constructor's path stores
    /// nothing into, and what `InitFields` defines the fields with at once. The compiler's rule,
    /// which no verifier can see: a field whose initialiser is a string literal holds undefined
    /// here, a placeholder (a heap value is none of these), every `NewStruct` of the class gives
    /// it an argument (the string, loaded into the window after the call's arguments), and the
    /// class's constructor has no `InitFields`. Empty for any other function.
    pub layout_values: Box<[Value]>,
    /// Measuring build: its calls since the profiler last read them (`profile.rs`).
    #[cfg(feature = "profile")]
    pub(crate) prof_calls: core::sync::atomic::AtomicU64,
}

/// A declared type the VM's typed opcodes understand.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ty {
    /// Any value: the generic path.
    Dyn,
    /// A double (the `..F` opcodes read it as a raw `f64`).
    F64,
    /// An int32 (the `..W` opcodes read its low 32 bits).
    I32,
}

/// A typed function's signature: one type per parameter, and the result's.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Sig {
    pub params: Vec<Ty>,
    pub ret: Ty,
}

impl Sig {
    /// Some parameter or the result is typed.
    pub fn typed(&self) -> bool {
        self.ret != Ty::Dyn || self.params.iter().any(|t| *t != Ty::Dyn)
    }
}

/// What a module slot holds, for the verifier: any value, a typed value (the slot starts as a
/// zero of its type: `Vm::eval_module`), a typed function of the module (`Proto::sig`; the
/// slot holds its closure or, until the declaration runs, undefined), or a host function the
/// module imports (`imports.rs`: import `i` of its table; the slot holds the function the link
/// put there, or undefined, and nothing writes it).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SlotTy {
    Dyn,
    F64,
    I32,
    Fn(u16),
    Host(u16),
}

impl SlotTy {
    /// What the slot holds before anything is stored in it.
    pub(crate) fn initial(self) -> Value {
        match self {
            SlotTy::F64 => Value::number(0.0),
            SlotTy::I32 => Value::int(0),
            SlotTy::Dyn | SlotTy::Fn(_) | SlotTy::Host(_) => Value::UNDEFINED,
        }
    }
}

/// An exception raised by an instruction whose index is in `start..end` is delivered to register
/// `reg` (with `set`) and the function continues at instruction `target`. The unwinder takes the
/// first entry that contains the instruction, so a `Proto` lists them innermost first. Entering
/// a `try` executes nothing.
#[derive(Clone, Copy, Debug)]
pub struct Handler {
    pub start: u32,
    pub end: u32,
    pub target: u32,
    pub reg: u8,
}

impl Proto {
    /// A function as the compiler made it.
    ///
    /// # Safety
    ///
    /// The interpreter runs `code` without checking it, so it must be bytecode as `tsundere-compiler`
    /// emits it for the module this proto becomes part of: every register operand below `nregs`,
    /// every constant index inside `k`, every function index and module slot one of that module,
    /// every jump inside `code`, `upvals` naming cells of the creating frame or closure, and the
    /// frame rules (docs/interpreter.md, "Frames") kept. `verify::verify` proves all of that of a module
    /// (its contract lists it), so for a module made with `Module::verified` only this is the
    /// caller's to keep: each heap value in `k` is a live string whose count the proto takes over
    /// (it releases them when dropped).
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn new(
        name: String,
        code: Vec<u32>,
        k: Vec<Value>,
        nparams: u8,
        nregs: u8,
        upvals: Vec<(bool, u8)>,
        handlers: Vec<Handler>,
    ) -> Proto {
        Proto {
            name,
            code,
            k,
            arrays: Vec::new(),
            nparams,
            nregs,
            length: nparams,
            rest: false,
            upvals,
            handlers,
            jit_entry: None,
            jit_tried: false,
            jit_wait: 0,
            jit_calls: 0,
            jit_callee_tried: false,
            jit_callee: None,
            frame_k: Vec::new(),
            release_end: nregs,
            flags: 0,
            inst_slots: 0,
            inst_shape: core::ptr::null_mut(),
            inst_fn_shape: core::ptr::null(),
            inst_proto_slot: 0,
            inst_epoch: 0,
            inst_epoch_at: core::ptr::null(),
            inst_free: core::ptr::null_mut(),
            inst_zeros: Box::new([]),
            inst_zeros_at: core::ptr::null(),
            inst_nzeros: 0,
            inst_whole: 0,
            sources: None,
            positions: Vec::new(),
            real_name: None,
            index: 0,
            slot_types: &[],
            imports: &[],
            sig: None,
            layout_fields: Box::new([]),
            hints: Box::new([]),
            layout_values: Box::new([]),
            #[cfg(feature = "profile")]
            prof_calls: core::sync::atomic::AtomicU64::new(0),
        }
    }

    /// Gives a typed function its signature (`Proto::sig`), which the verifier checks the
    /// function and its calls against.
    pub fn with_sig(mut self, sig: Sig) -> Proto {
        self.sig = Some(sig);
        self
    }

    /// The declared kind of the value the instruction at `pc` works on (`hints`), when the source
    /// gave one.
    pub fn hint(&self, pc: usize) -> Option<u8> {
        self.hints.binary_search_by_key(&(pc as u32), |h| h.0).ok().map(|k| self.hints[k].1)
    }

    /// Gives a class constructor its layout (`Proto::layout_fields`), which the verifier checks:
    /// a class's constructor, at most `func::MAX_LAYOUT_FIELDS` distinct names (of any kinds).
    pub fn with_layout_fields(mut self, fields: Vec<(u32, Ty)>) -> Proto {
        self.layout_fields = fields.into_boxed_slice();
        self
    }

    /// Gives a base class's constructor with a layout the values of its fields once its
    /// initialisers ran (`Proto::layout_values`, a placeholder for a string's), which the verifier
    /// checks: one for each layout field, no heap value, a number's field's of its kind.
    pub fn with_layout_values(mut self, values: Vec<Value>) -> Proto {
        self.layout_values = values.into_boxed_slice();
        self
    }

    /// Says where the instructions came from: `positions` are ascending by instruction, each
    /// naming one of `sources` (the module's); an instruction's position is that of the last one
    /// at or before it.
    pub fn with_positions(mut self, sources: std::sync::Arc<[crate::trace::Source]>, positions: Vec<crate::trace::Pos>) -> Proto {
        self.sources = Some(sources);
        self.positions = positions;
        self
    }

    /// The name a stack shows for this function, when it is not `name`.
    pub fn with_real_name(mut self, name: Option<String>) -> Proto {
        self.real_name = name.filter(|n| *n != self.name).map(String::into_boxed_str);
        self
    }

    /// The debug information: the module's sources (None without it), the positions, the real
    /// name.
    pub fn debug(&self) -> (Option<&[crate::trace::Source]>, &[crate::trace::Pos], Option<&str>) {
        (self.sources.as_deref(), &self.positions, self.real_name.as_deref())
    }

    /// Sets `length` and whether the last parameter is a rest parameter.
    ///
    /// # Safety
    ///
    /// With `rest`, the function has at least one parameter and its last parameter's register is
    /// one the bytecode expects to find an array in on entry (the calls put it there).
    pub unsafe fn with_params(mut self, length: u8, rest: bool) -> Proto {
        self.length = length;
        self.rest = rest;
        self
    }

    /// Puts the module's slots and functions, the array templates and the module's context in
    /// front of the constants (`frame_k`).
    fn link(&mut self, slots: *mut Value, protos: *mut Proto, context: u32) {
        let mut k = Vec::with_capacity(MODULE_WORDS + self.k.len());
        k.push(Value::raw_ptr(slots));
        k.push(Value::raw_ptr(protos));
        k.push(Value::raw_ptr(self.arrays.as_ptr()));
        k.push(Value(context as u64));
        k.extend_from_slice(&self.k);
        self.frame_k = k;
    }

    /// Makes the function's returns release its registers from R0 to `end` (at most `nregs`): its
    /// `release_end`, and the B of each of its `Ret` / `RetUndef` (the bytecode's B is `nregs`,
    /// which the verifier proves; this is the loaded code's, as an inline cache is). Through raw
    /// pointers: the interpreter may be running the function (`interp::calls::extra_args`).
    ///
    /// # Safety
    ///
    /// `p` is a live function of a loaded module whose code starts at `code`; no frame of it holds
    /// a heap value it owns in a register from `end` on (`verify::release_ends`), and `end` is no
    /// lower than its `release_end` once a call passed it arguments up to there.
    pub(crate) unsafe fn set_release_end(p: *mut Proto, code: *mut u32, end: u8) {
        unsafe {
            (*p).release_end = end;
            let n = (*p).code.len();
            let mut pc = 0;
            while pc < n {
                let w = *code.add(pc);
                let op = crate::opcode::op_of(w);
                if op == Op::Ret || op == Op::RetUndef {
                    *code.add(pc) = (w & !(0xff << 16)) | (end as u32) << 16;
                }
                pc += crate::opcode::len(op);
            }
        }
    }

    /// Gives each object literal's shape (`NewObj`'s operand, made by the compiler before any VM
    /// with no prototype) the realm's `Object.prototype`: the same keys over the root of that
    /// prototype. Once, when the module is loaded, so `NewObj` stays one load of its shape.
    fn literals_in_realm(&mut self) {
        let op = unsafe { (*rt::rt()).object_proto };
        if op.is_null() {
            return;
        }
        let mut pc = 0;
        while pc < self.code.len() {
            let op_code = crate::opcode::op_of(self.code[pc]);
            if op_code == Op::NewObj {
                let words = &mut self.code[pc + 1..pc + 3];
                let shape = (words[0] as u64 | (words[1] as u64) << 32) as *mut crate::rt::Shape;
                let moved = unsafe { crate::shape::with_proto(shape, op) } as u64;
                (words[0], words[1]) = (moved as u32, (moved >> 32) as u32);
            }
            pc += crate::opcode::len(op_code);
        }
    }

    /// The type of slot `slot` of its module, once the module is loaded.
    pub fn slot_type(&self, slot: usize) -> Option<SlotTy> {
        // SAFETY: the module's slot types live as long as its functions (`Vm::load`).
        unsafe { (&(*self.slot_types)).get(slot).copied() }
    }

    /// The import of slot `slot` of its module (`SlotTy::Host`), once the module is loaded.
    pub fn import_of(&self, slot: usize) -> Option<&crate::imports::Import> {
        match self.slot_type(slot)? {
            // SAFETY: the module's imports live as long as its functions (`Vm::load`).
            SlotTy::Host(i) => unsafe { (&(*self.imports)).get(i as usize) },
            _ => None,
        }
    }

    /// What a closure's `k` points at: the constants, after the module's words.
    fn frame_constants(&self) -> *const Value {
        debug_assert!(!self.frame_k.is_empty(), "a closure of a module that was not loaded");
        unsafe { self.frame_k.as_ptr().add(MODULE_WORDS) }
    }
}

/// The words in front of a frame's constants: the module's slots, the module's functions, the
/// function's array templates, the module's context.
pub(crate) const MODULE_WORDS: usize = 4;

/// The context of the module whose function has the constants `k` (a closure's `k`, a frame's):
/// the word just in front of them (`Proto::frame_k`).
///
/// # Safety
///
/// `k` is the constants of a function of a loaded module.
#[inline(always)]
pub(crate) unsafe fn context_of_k(k: *const Value) -> u32 {
    unsafe { (*k.sub(1)).0 as u32 }
}

impl Drop for Proto {
    fn drop(&mut self) {
        // A module can be dropped outside a VM (a compiled module never run).
        let _rt = rt::lock();
        for v in self.k.drain(..) {
            if v.is_heap() {
                unsafe { decref(v) };
            }
        }
    }
}

/// Why a module was not run (`Vm::eval_module`, `host::Vm::eval_in`): nothing of it ran and
/// nothing of it is kept. Beside the Error made of its text, so that a host tells it from what a
/// program threw without the text.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum NotRun {
    /// The verifier (`TSUN_VERIFY=1`) or the realm refused it: the reason.
    Refused(String),
    /// Its imports do not link to the bridges of the context it was loaded in: every problem.
    Link(crate::imports::LinkError),
}

impl core::fmt::Display for NotRun {
    /// The text of the Error it is made: the reason, or the link's lines.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            NotRun::Refused(why) => f.write_str(why),
            NotRun::Link(e) => e.fmt(f),
        }
    }
}

/// The JIT, when one is linked in: asked once per function to compile it, when `JIT_WAIT` says,
/// or the first time a closure of it is created without one. The VM knows nothing else about it
/// (see `JitEntry`).
pub static mut JIT_COMPILE: Option<unsafe fn(*mut Proto) -> Option<JitEntry>> = None;

/// When the JIT compiles a function, asked once, when its first closure is made: after that many
/// calls (`interp::jit::lazy_entry` counts them), never (`JIT_NEVER`: it would not compile it), or
/// at once (0, as without this).
pub static mut JIT_WAIT: Option<unsafe fn(*const Proto) -> u32> = None;

/// The JIT again, for a function it left interpreted (no typed code, or too little of it) that
/// compiled code calls: asked once, at the function's `JIT_CALLEE_CALLS`th call from compiled code
/// (`interp::jit::callee_compile`). It compiles a small function whatever its instructions are, so that
/// compiled callers enter it directly, where a call of an interpreted function is a nested run of
/// the interpreter.
pub static mut JIT_COMPILE_CALLEE: Option<unsafe fn(*mut Proto) -> Option<JitEntry>> = None;

/// The JIT told that compiled code of `p` left to the interpreter before the instruction at the
/// index (not at a return, not with an exception, not having done nothing): where a guess it was
/// compiled with failed, the JIT counts, and compiles the function again without the guess once
/// it failed too often (its `left`). The interpreter goes on with the call whatever it does.
pub static mut JIT_LEFT: Option<unsafe fn(*mut Proto, u32)> = None;

/// What the JIT is asked before functions are freed: those at the addresses of `Some(range)` (a
/// freed context's module no closure of which is left, `gc.rs`), or every function (`None`: the
/// VM is dropped). It knows functions by address (the callees its call sites saw, those whose
/// bodies it compiled into their callers), and an address may come back as another function. It
/// answers false for a module that has to stay loaded: code that may still run holds a body of
/// one of its functions, behind a test of that address. Otherwise it forgets what it knew of them.
pub static mut JIT_FORGET: Option<unsafe fn(Option<core::ops::Range<usize>>) -> bool> = None;

/// The calls from compiled code after which `JIT_COMPILE_CALLEE` is asked: the JIT's count, set
/// with the hook (`tsundere_jit::callee_calls`).
pub static mut JIT_CALLEE_CALLS: u32 = 2;

/// `JIT_WAIT`'s answer for a function the JIT would not compile.
pub const JIT_NEVER: u32 = u32::MAX;

/// A compiled source file. Module-scope bindings are slots, resolved at compile time.
///
/// The parts are read-only once made: the bytecode indexes them, so a change could send it out
/// of bounds. Not `Send`: its constants are values of this thread's runtime.
pub struct Module {
    protos: Vec<Proto>,
    main: usize,
    /// One name per slot; the first are the realm's globals (`Realm::global_names`).
    slots: Vec<String>,
    /// What each slot holds (`SlotTy`), one per slot.
    slot_types: Vec<SlotTy>,
    /// The host functions it imports (`imports.rs`), each the `SlotTy::Host` of one slot.
    imports: crate::imports::Imports,
}

impl Module {
    /// # Safety
    ///
    /// The protos were made together for this module (`Proto::new`): their function indices are
    /// indices into `protos` and their module slots indices into `slots`, whose first names are
    /// the globals in the order the VM fills them; `slot_types` has one entry per slot. `main` is
    /// the top-level code's index. `verify::verify` proves the rest of what the interpreter
    /// assumes of the bytecode (docs/bytecode.md, "The verifier").
    pub unsafe fn new(protos: Vec<Proto>, main: usize, slots: Vec<String>, slot_types: Vec<SlotTy>) -> Module {
        assert!(main < protos.len(), "the module's main function is not one of its functions");
        assert!(slot_types.len() == slots.len(), "a module slot without a type");
        Module { protos, main, slots, slot_types, imports: Default::default() }
    }

    /// A module of functions made elsewhere (a loader, a host): its bytecode is not trusted but
    /// verified (`verify::verify`), and the module is refused with the verifier's reason when
    /// that cannot prove the interpreter runs it safely. What it still takes on trust is each
    /// function's constants, `Proto::new`'s to vouch for.
    pub fn verified(protos: Vec<Proto>, main: usize, slots: Vec<String>, slot_types: Vec<SlotTy>) -> Result<Module, crate::verify::VerifyError> {
        let m = Module { protos, main, slots, slot_types, imports: Default::default() };
        crate::verify::verify(&m)?;
        Ok(m)
    }

    /// The module with this import table (`imports.rs`): its slots of type `SlotTy::Host(i)` are
    /// import `i`'s. The verifier checks the two together (`verify`).
    pub fn with_imports(mut self, imports: crate::imports::Imports) -> Module {
        self.imports = imports;
        self
    }

    /// The host functions it imports, and the bridges it needs.
    pub fn imports(&self) -> &crate::imports::Imports {
        &self.imports
    }

    /// The import table, to change (see `protos_mut`).
    ///
    /// # Safety
    ///
    /// As `protos_mut`.
    pub unsafe fn imports_mut(&mut self) -> &mut crate::imports::Imports {
        &mut self.imports
    }

    /// The functions, `main`, the slots' names and their types, to make another module of
    /// (`Module::verified`).
    pub fn into_parts(self) -> (Vec<Proto>, usize, Vec<String>, Vec<SlotTy>) {
        (self.protos, self.main, self.slots, self.slot_types)
    }

    pub fn protos(&self) -> &[Proto] {
        &self.protos
    }

    /// The functions, to change: what a test that mutates bytecode does (`tsun`'s `fuzz` feature).
    ///
    /// # Safety
    ///
    /// The module is not run unless the changed bytecode keeps `Proto::new`'s contract, which
    /// `verify::verify` decides (it rejects what it cannot prove).
    pub unsafe fn protos_mut(&mut self) -> &mut [Proto] {
        &mut self.protos
    }

    pub fn main(&self) -> usize {
        self.main
    }

    pub fn slots(&self) -> &[String] {
        &self.slots
    }

    pub fn slot_types(&self) -> &[SlotTy] {
        &self.slot_types
    }

    /// The slot types, to change (see `protos_mut`).
    ///
    /// # Safety
    ///
    /// As `protos_mut`; the length stays one per slot.
    pub unsafe fn slot_types_mut(&mut self) -> &mut [SlotTy] {
        &mut self.slot_types
    }
}

const STACK_SLOTS: usize = 1 << 20;

/// The native stack a VM may use below the point where the host entered it, by default: the host's
/// call runs the interpreter, and each native function that calls back into JS runs it again,
/// nested, on the native stack (`call_at`); the conversions of nested values recurse on it too.
/// Past the budget either raises JS's stack-overflow RangeError (`rt::stack_exhausted`). A level of
/// a recursion through `map` takes about 0.7 KB on x64 Windows, so this allows about 350 levels.
/// It leaves 768 KB of a 1 MB main thread (Windows, the default) for what runs between two checks
/// (a native's own frame; the JIT compiles on a stack of its own where this one is short,
/// `tsundere-jit`'s `COMPILE_STACK`) and half of a 512 KB thread (macOS's secondary threads).
/// `Vm::set_stack_budget` changes it for a host that knows its thread.
pub const DEFAULT_STACK_BUDGET: usize = 256 << 10;

/// What describes a native function's call to `Cx`: written by the interpreter before it calls
/// the native (`call_native`), put back by `Cx::call` after a nested run wrote its own.
#[derive(Clone, Copy)]
pub(crate) struct NativeCall {
    /// The first stack slot above the call's arguments. By the frame rules nothing live is at or
    /// above it, so `Cx::call` builds its pseudo-frame there.
    pub top: *mut Value,
    /// The call is `new`'s: the new target (borrowed), which `Cx::new_instance` takes its
    /// prototype from (a subclass of the native's class). Set only around a constructor's call
    /// (`calls::construct`) and undefined otherwise, so that a plain call costs one
    /// store, of `top`.
    pub new_target: Value,
}

/// A module the VM has loaded: its functions and its slots. Kept until the VM is dropped, since
/// its closures can outlive its top-level code (on a prototype every module shares).
struct Loaded {
    module: Module,
    slots: Vec<Value>,
    /// The context it was loaded in (`context.rs`).
    context: u32,
}

/// Whether a VM exists: the runtime state is process-wide, so there is one at a time.
pub(crate) static VM_LIVE: AtomicBool = AtomicBool::new(false);

/// One name's place in a global object: the slot of a data property `atom` of the shape `stamp`
/// says: a dictionary shape's state (`Shape::stamp`) or a tree shape's address; 0 is no entry.
/// Either says which layout alone, so contexts share the table.
#[derive(Clone, Copy)]
pub(crate) struct GlobalHit {
    pub(crate) stamp: u64,
    pub(crate) atom: u32,
    pub(crate) slot: u32,
}

/// The size of `Vm::global_hits`, a power of two: a name's entry is its atom's low bits.
pub(crate) const GLOBAL_HITS: usize = 128;

/// Hot fields first: the interpreter reads them through a raw pointer.
#[repr(C)]
pub struct Vm {
    pub(crate) stack_end: *mut Value,
    /// The thrown value while an exception propagates (owned): set by `throw` (`error.rs`),
    /// moved into a handler's register by the unwinder, or taken by the host.
    pub(crate) exception: Value,
    /// The innermost native call (`Cx`).
    pub(crate) native: NativeCall,
    /// The new target a `New` hands to the JS constructor it enters, for that frame's first
    /// instruction to take (`NewTarget`): undefined at any other time, so that a function called
    /// without `new` finds it undefined. Owned; the unwinder drops one left behind by a call that
    /// failed before its frame started.
    pub(crate) new_target: Value,
    /// How the generator being resumed continues, and the value sent to it (owned), for the
    /// `Resume` it stopped before (`interp/generator.rs`).
    pub(crate) gen_mode: crate::interp::ResumeMode,
    pub(crate) gen_value: Value,
    /// The jobs waiting to run (a promise's reactions): each a native function, its arguments
    /// (owned) and the context that was current when it was queued (`context.rs`, "Calls"), run
    /// in order by `run_jobs` when the host's call into the VM is over.
    pub(crate) jobs: std::collections::VecDeque<(crate::native::NativeFn, Vec<Value>, u32)>,
    /// Interpreter runs in progress (`call_at`): 0 when the host may call.
    pub(crate) nesting: u32,
    /// The native stack the VM may use below the host's entry (`DEFAULT_STACK_BUDGET`).
    stack_budget: usize,
    stack: Vec<Value>,
    /// Every module run on this VM, in order.
    modules: Vec<Loaded>,
    /// The contexts (`context.rs`): the current one's entry is a placeholder, its state is the
    /// statics'.
    pub(crate) contexts: Vec<crate::context::Context>,
    pub(crate) current: u32,
    /// Where the global objects' data properties are, by name (`interp::base::get_global`).
    pub(crate) global_hits: [GlobalHit; GLOBAL_HITS],
    /// The frames the pending exception has unwound, as the lines of its `stack` (`trace.rs`),
    /// while it is an error that has none.
    pub(crate) trace: String,
    pub(crate) trace_frames: u8,
    pub(crate) tracing: bool,
    /// The heap size, in pages, at which the host's next call collects (`gc.rs`, "When"), and
    /// how far the heap grows before that (`set_auto_collect`: `None` never, 0 the VM's rule).
    pub(crate) collect_at: usize,
    pub(crate) auto_collect: Option<usize>,
    /// The host's listener for promises rejected with no handler (`host.rs`), and its data.
    pub(crate) rejection: Option<(crate::host::RejectionHook, *mut core::ffi::c_void)>,
    /// An operation of the host's runs (`Vm::enter`), not JS below a nested run of it: a JS
    /// function it calls, constructs or runs as an accessor or a conversion is entered in its own
    /// context (`run_from_host`; `context.rs`, "Calls").
    pub(crate) host_call: bool,
    /// The closure in a pseudo-frame's callee slot (one count, the VM's; a pseudo-frame takes one
    /// more while it exists).
    host_closure: Value,
    /// The pseudo-frame's code: `CallM 0 n; Halt`, and the `Halt` an exception that no handler
    /// caught ends at (the unwinder sends it there). Every pseudo-frame runs this code: the
    /// `CallM` is executed once, when the run starts, so a nested run may rewrite its operand.
    pub(crate) host_code: [u32; 3],
    /// The host's bridges, every context's (`imports.rs`): what a module's imports link to.
    pub(crate) bridges: crate::imports::Bridges,
    /// The frame whose instruction compiled code is running through the interpreter's handler (a
    /// step, `interp/jit`): an exception that instruction raises is not unwound (`throw.rs`),
    /// and the unwinder says so by setting this to null. Null at any other time.
    pub(crate) jit_step_base: *mut Value,
    /// The runtime, this thread's until the VM is dropped or handed to another thread
    /// (`adopt_thread`, rt.rs). Last: it is released after everything else the drop does.
    _runtime: rt::RuntimeGuard,
}

impl Vm {
    /// Measuring build: the bounds of the value stack, as addresses.
    #[cfg(feature = "profile")]
    #[inline(always)]
    pub(crate) fn stack_lo(&self) -> (usize, usize) {
        (self.stack.as_ptr() as usize, self.stack.as_ptr() as usize + self.stack.len() * 8)
    }
    /// Measuring build: every function of every module loaded.
    #[cfg(feature = "profile")]
    pub(crate) fn each_proto(&self, mut f: impl FnMut(&Proto)) {
        for m in &self.modules {
            for p in &m.module.protos {
                f(p);
            }
        }
    }
    /// The VM, with the objects of `realm` (the builtins: `tsundere_builtins::REALM`). One exists at
    /// a time: the runtime state is process-wide (rt.rs), so a second one on the same thread is
    /// an error, and one on another thread waits until this one is dropped.
    pub fn new(realm: &'static Realm) -> Box<Vm> {
        let runtime = rt::lock();
        assert!(!VM_LIVE.swap(true, Ordering::Relaxed), "a VM exists already: the runtime state is process-wide");
        // Also the function shape, whose prototype is the realm's `Function.prototype`.
        realm::init(realm);
        // Every stack slot above a live frame holds a value that needs no release (see `op_ret`),
        // which starts with all of them undefined.
        let mut stack = vec![Value::UNDEFINED; STACK_SLOTS];
        let stack_end = unsafe { stack.as_mut_ptr().add(STACK_SLOTS) };
        Box::new(Vm {
            stack_end,
            exception: Value::UNDEFINED,
            native: NativeCall { top: core::ptr::null_mut(), new_target: Value::UNDEFINED },
            new_target: Value::UNDEFINED,
            gen_mode: crate::interp::ResumeMode::Next,
            gen_value: Value::UNDEFINED,
            jobs: std::collections::VecDeque::new(),
            nesting: 0,
            stack_budget: DEFAULT_STACK_BUDGET,
            stack,
            modules: Vec::new(),
            contexts: vec![crate::context::Context::parked()],
            current: 0,
            global_hits: [GlobalHit { stamp: 0, atom: 0, slot: 0 }; GLOBAL_HITS],
            trace: String::new(),
            trace_frames: 0,
            tracing: false,
            collect_at: crate::gc::FIRST_PAGES,
            auto_collect: Some(0),
            rejection: None,
            host_call: false,
            // The pseudo-frame the host calls from: a closure with no constants and no `Proto`,
            // which is where the unwinder stops.
            host_closure: {
                let c = new_closure_raw(core::ptr::null(), core::ptr::null(), 0, 0, 0, core::ptr::null());
                // It is no context's: with the first context's `Function.prototype` behind its shape
                // it would keep that context's builtins alive for good (`gc.rs`, "Contexts").
                unsafe { (*c.ptr::<Obj>()).shape = rt::function_root(core::ptr::null_mut(), false) };
                c
            },
            host_code: [0, enc_abc(Op::Halt, 0, 0, 0), enc_abc(Op::Halt, 0, 1, 0)],
            bridges: Default::default(),
            jit_step_base: core::ptr::null_mut(),
            _runtime: runtime,
        })
    }

    /// Takes the module, fills the builtin slots and runs its top-level code. `Err`: the text of
    /// the exception no handler caught (its ToString, as far as it converts: `display`), which
    /// the VM has released. The module stays loaded until the VM is dropped (its closures may
    /// outlive its top-level code), so modules run one after another share the prototypes.
    pub fn run_module(&mut self, module: Module) -> Result<(), String> {
        unsafe {
            match self.eval_module(module) {
                Ok(v) => {
                    decref_if_heap(v);
                    Ok(())
                }
                Err((e, _)) => {
                    let text = self.uncaught_text(e);
                    decref_if_heap(e);
                    Err(text)
                }
            }
        }
    }

    /// What to print for a value nothing caught: its ToString, as JS would convert it (an
    /// object's own `toString`), or the fixed text when that throws in its turn.
    fn uncaught_text(&mut self, e: Value) -> String {
        if !e.is_object() {
            return convert::display(e);
        }
        let h = unsafe { crate::native::Handle::borrow(&e) };
        match self.enter(|cx| cx.to_rust_string(h).map_err(|t| drop(cx.catch(t)))) {
            Ok(text) => text,
            Err(()) => convert::display(e),
        }
    }

    /// `run_module` for a host that wants the values: what the top-level code returned
    /// (undefined), or the exception no handler caught; either is owned by the caller. A module
    /// the verifier rejects (`TSUN_VERIFY=1`) or whose imports do not link is an Error with the
    /// reason, nothing of it run, and the reason beside it (`NotRun`), which tells the host so
    /// without the text; `None` beside what the module threw.
    pub(crate) fn eval_module(&mut self, module: Module) -> Result<Value, (Value, Option<NotRun>)> {
        check_broken();
        let protos = match self.load(module, false) {
            Ok(p) => p,
            Err(why) => return Err((error::new_error(error::Kind::Error, Some(crate::string::from_str(&why.to_string()))), Some(why))),
        };
        let main = unsafe { new_closure(protos, core::ptr::null_mut()) };
        // SAFETY: `main` is the closure just made, alive until the release below. A host that
        // evaluates from inside one of its functions (a bundle that starts another) runs it above
        // that call, as any call back into JS.
        let r = unsafe {
            if self.running() {
                match crate::js::Js::native(self).call(main, Value::UNDEFINED, &[]) {
                    Value::EXCEPTION => Err(self.take_exception()),
                    v => Ok(v),
                }
            } else {
                self.call(main, &[])
            }
        };
        unsafe { decref(main) };
        r.map_err(|e| (e, None))
    }

    /// Loads a module without running it: its functions linked to its slots, as `run_module`
    /// leaves them before the top-level code runs. For a tool that compiles every function ahead
    /// of time (`tsun-dev verify --jit`); nothing of the module runs. `Err` for a module the
    /// verifier rejects (`TSUN_VERIFY=1`). Its imports are linked leniently: one the host lacks,
    /// or whose function does not fit its declaration, holds undefined (`Vm::link`).
    pub fn load_module(&mut self, module: Module) -> Result<&mut [Proto], String> {
        self.load(module, true).map_err(|e| e.to_string())?;
        let loaded = self.modules.last_mut().unwrap();
        Ok(&mut loaded.module.protos)
    }

    /// `eval_module` up to its top-level code: the module loaded and linked, its main function;
    /// `Err` with the reason for a module the verifier rejects (`TSUN_VERIFY=1`) or whose imports
    /// do not link to the current context's bridges (`Vm::link`: every problem listed; nothing of
    /// the module is kept). `lenient`: `link`'s.
    fn load(&mut self, module: Module, lenient: bool) -> Result<*mut Proto, NotRun> {
        // `TSUN_VERIFY=1`: no module runs that the verifier does not accept; the host gets the
        // reason (`eval_module`'s error).
        if crate::verify::enabled()
            && let Err(e) = crate::verify::verify(&module)
        {
            return Err(NotRun::Refused(format!("bytecode verification failed: {e}")));
        }
        // The compiler resolved the globals to the first slots by name; the slots are filled in
        // the realm's order, so the two must be the same list. A global's slot holds whatever the
        // realm or the host put there: it is no typed slot. The verifier proves both when a VM
        // exists; a module made by hand that was not verified is refused here.
        let names = realm::realm().global_names();
        realm::check_globals(realm::realm(), &module.slots, &module.slot_types).map_err(NotRun::Refused)?;
        // The host functions it imports, before anything else is made: a module that does not
        // link leaves nothing behind.
        let linked = if module.imports.functions.is_empty() && module.imports.bridges.is_empty() {
            Vec::new()
        } else {
            self.link(&module.imports, self.current, lenient).map_err(NotRun::Link)?
        };
        // A typed slot holds a zero of its type from the start, so a typed read finds one
        // whatever runs first; an import's holds what the link found.
        let mut slots: Vec<Value> = module.slot_types.iter().map(|t| t.initial()).collect();
        for (slot, t) in slots.iter_mut().zip(&module.slot_types) {
            if let SlotTy::Host(i) = *t {
                *slot = linked.get(i as usize).copied().unwrap_or(Value::UNDEFINED);
                unsafe { incref_if_heap(*slot) };
            }
        }
        for v in linked {
            unsafe { decref_if_heap(v) };
        }
        for (slot, v) in slots.iter_mut().zip(realm::globals()) {
            *slot = v;
        }
        // A global the host replaced on the global object before this module (its own `console`)
        // is what the module sees: the bindings are taken from the object as it is now. A name
        // it removed, or made an accessor, keeps the builtin.
        unsafe {
            let g = realm::global_this();
            if g.is_object() {
                let o = g.ptr::<Obj>();
                for (slot, name) in slots.iter_mut().zip(&names) {
                    let Some(at) = (*(*o).shape).find(intern(name)) else { continue };
                    if (*(*o).shape).flag(at) & crate::shape::ACCESSOR != 0 {
                        continue;
                    }
                    let now = crate::object::slot_value(o, at);
                    if now != *slot {
                        incref_if_heap(now);
                        decref_if_heap(core::mem::replace(slot, now));
                    }
                }
            }
        }
        // The registers each function's returns release, from the verifier's dataflow (not from
        // the module's maker): computed before the module moves.
        let release = crate::verify::release_ends(&module);
        self.modules.push(Loaded { module, slots, context: self.current });
        let loaded = self.modules.last_mut().unwrap();
        // The interpreter rewrites instructions in place (inline caches), so it gets the code
        // through a mutable pointer. The vectors are never resized from here on: the pointers
        // stay valid until the VM is dropped.
        let slots = loaded.slots.as_mut_ptr();
        let protos = loaded.module.protos.as_mut_ptr();
        let context = loaded.context;
        let types: *const [SlotTy] = loaded.module.slot_types.as_slice();
        // The vectors' buffers, which stay where they are while the module is loaded (the
        // `Loaded` itself moves when the list grows).
        let imports: *const [crate::imports::Import] = loaded.module.imports.functions.as_slice();
        for (i, p) in loaded.module.protos.iter_mut().enumerate() {
            p.index = i as u32;
            p.slot_types = types;
            p.imports = imports;
            p.link(slots, protos, context);
            p.literals_in_realm();
            if release[i] < p.nregs {
                let code = p.code.as_mut_ptr();
                unsafe { Proto::set_release_end(p, code, release[i]) };
            }
        }
        Ok(unsafe { protos.add(loaded.module.main) })
    }

    /// The modules of contexts the host has freed: each one's index and the addresses its
    /// functions take (a closure's `proto` is one of them).
    pub(crate) fn freed_modules(&self) -> Vec<(usize, core::ops::Range<usize>)> {
        self.modules
            .iter()
            .enumerate()
            .filter(|(_, m)| !self.contexts[m.context as usize].live)
            .map(|(i, m)| {
                let r = m.module.protos.as_ptr_range();
                (i, r.start as usize..r.end as usize)
            })
            .collect()
    }

    /// Forgets every shape a cache holds: shapes were freed, and a cache knows a shape by its
    /// address. Each cached property instruction of every loaded function goes back to its
    /// first form (it caches again when it next runs), each constructor forgets the shape of
    /// its instances, and the shared cache is emptied.
    pub(crate) fn forget_shapes(&mut self) {
        self.global_hits = [GlobalHit { stamp: 0, atom: 0, slot: 0 }; GLOBAL_HITS];
        use crate::opcode::{Op, len, op_of};
        for m in self.modules.iter_mut() {
            for p in m.module.protos.iter_mut() {
                p.inst_shape = core::ptr::null_mut();
                p.inst_fn_shape = core::ptr::null();
                p.inst_whole = 0;
                let mut pc = 0;
                while pc < p.code.len() {
                    let op = op_of(p.code[pc]);
                    let first = match op {
                        Op::GetPropOwn | Op::GetPropProto | Op::GetPropExtra | Op::GetArrLen | Op::GetPropGetter | Op::GetPropPoly => Some(Op::GetProp),
                        Op::SetPropOwn | Op::SetPropExtra | Op::SetPropAdd | Op::SetPropSetter | Op::SetPropPoly | Op::SetPropNum => Some(Op::SetProp),
                        _ => None,
                    };
                    if let Some(first) = first {
                        p.code[pc] = (p.code[pc] & !0xFF) | first as u32;
                    }
                    // A typed field's guard (`interp/fields.rs`): its cache emptied (C, the slot
                    // the guard was proved for, is read only with it).
                    if matches!(
                        op,
                        Op::GetFieldF
                            | Op::GetFieldW
                            | Op::SetFieldF
                            | Op::SetFieldW
                            | Op::GetFieldV
                            | Op::GetFieldNF
                            | Op::GetFieldNW
                            | Op::GetPropN
                            | Op::GetFieldD
                            | Op::SetFieldD
                            | Op::GetElemFN
                            | Op::GetElemFNI
                    ) {
                        p.code[pc + 2] = 0;
                        p.code[pc + 3] = 0;
                    }
                    // A field's definition (`interp/define.rs`): its cache emptied (its words read
                    // the slot, the kind and the shape an add arrives at by the shape it holds).
                    if op == Op::DefField {
                        p.code[pc + 2..pc + len(op)].fill(0);
                    }
                    // An inlined getter's guard (`interp/guards.rs`): its cache (shape, slot
                    // address, epoch) emptied; its name, function and miss kept.
                    if op == Op::GuardGetter {
                        p.code[pc + 2..pc + 7].fill(0);
                    }
                    crate::interp::forget_private(op, &mut p.code, pc);
                    pc += len(op);
                }
            }
        }
        crate::interp::clear_poly();
        // Compiled code's field groups, each proved by a shape it keeps.
        #[cfg(feature = "jit")]
        crate::interp::jit::forget_groups();
    }

    /// Drops the modules at these indices: nothing points into their code any more.
    pub(crate) fn drop_modules(&mut self, mut indices: Vec<usize>) {
        indices.sort_unstable();
        for i in indices.into_iter().rev() {
            drop(self.modules.remove(i));
        }
    }

    /// Releases the values of the top-level declarations of a context's modules (`free_context`).
    pub(crate) fn release_context_slots(&mut self, context: u32) {
        for m in self.modules.iter_mut().filter(|m| m.context == context) {
            // A typed slot goes back to its zero: a closure of the freed context that is still
            // called reads it as its type.
            for (v, t) in m.slots.iter_mut().zip(&m.module.slot_types) {
                let old = core::mem::replace(v, t.initial());
                unsafe { decref_if_heap(old) };
            }
        }
    }

    /// Whether an interpreter run or a job is in progress.
    pub(crate) fn running(&self) -> bool {
        self.nesting != 0
    }

    pub(crate) fn stack_budget(&self) -> usize {
        self.stack_budget
    }

    pub(crate) fn stack_bottom(&mut self) -> *mut Value {
        self.stack.as_mut_ptr()
    }

    /// The native stack the VM may use below the point where the host calls it, in bytes
    /// (`DEFAULT_STACK_BUDGET`). A host on a thread with a smaller or larger stack sets it.
    pub fn set_stack_budget(&mut self, bytes: usize) {
        self.stack_budget = bytes;
    }

    /// Calls a function value from the host. `Ok`: the result, `Err`: the exception no handler
    /// caught; either is owned by the caller. The arguments are borrowed. Only when nothing runs:
    /// it starts at the bottom of the register stack, and where it is called from is where the
    /// native stack budget is measured from. A JS function runs in its own context
    /// (`run_from_host`).
    ///
    /// # Safety
    ///
    /// `f` and every argument are live values of this VM (`Value::from_bits`), kept alive by the
    /// caller for the call.
    pub unsafe fn call(&mut self, f: Value, args: &[Value]) -> Result<Value, Value> {
        check_broken();
        assert!(self.nesting == 0, "Vm::call from the host while the VM runs");
        unsafe { (*rt::rt()).stack_limit = rt::stack_position().saturating_sub(self.stack_budget) };
        let bottom = self.stack.as_mut_ptr();
        let host = core::mem::replace(&mut self.host_call, true);
        let r = unsafe { self.call_at(bottom, f, Value::UNDEFINED, args) };
        self.host_call = host;
        unsafe { (*rt::rt()).stack_limit = 0 };
        match r {
            Value::EXCEPTION => Err(self.take_exception()),
            v => Ok(v),
        }
    }

    /// Runs the waiting jobs until none is left, those they add included: what the host does
    /// after each of its calls into the VM (a module's top-level code, a callback), which is
    /// when JS runs a promise's reactions. `Err`: the text of the first exception a job let out
    /// (a reaction job catches what its handler throws, so this is an engine or builtin fault);
    /// the others still ran.
    pub fn run_jobs(&mut self) -> Result<(), String> {
        let mut first = None;
        while let Some(r) = self.run_job() {
            if let Err(e) = r {
                first.get_or_insert_with(|| crate::string::convert::display(e));
                unsafe { decref_if_heap(e) };
            }
        }
        match first {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    /// Runs the job that waits longest: `None` when none waits, `Err` with what it threw (owned).
    /// It runs in the context that was current when it was queued, which stays the current one
    /// after it (as `enter_in` leaves one at the host's level); a job of a context the host has
    /// freed since is dropped: its values are released, nothing runs (`Ok`).
    pub(crate) fn run_job(&mut self) -> Option<Result<(), Value>> {
        check_broken();
        assert!(self.nesting == 0, "a job run while the VM runs");
        let (f, args, context) = self.jobs.pop_front()?;
        if !self.context_live(context) {
            for v in args {
                unsafe { decref_if_heap(v) };
            }
            return Some(Ok(()));
        }
        self.switch(context);
        Some({
            unsafe {
                (*rt::rt()).stack_limit = rt::stack_position().saturating_sub(self.stack_budget);
                // The job's window at the bottom of the stack: `this`, then the arguments, which
                // move in with their counts.
                let this = self.stack.as_mut_ptr();
                interp::set(this, Value::UNDEFINED);
                let n = args.len();
                for (i, v) in args.into_iter().enumerate() {
                    interp::set(this.add(1 + i), v);
                }
                self.nesting += 1;
                let running = Running;
                let r = interp::call_native(self, f, this, n);
                running.end();
                self.nesting -= 1;
                (*rt::rt()).stack_limit = 0;
                for i in 0..=n {
                    interp::set(this.add(i), Value::UNDEFINED);
                }
                if r == Value::EXCEPTION {
                    Err(self.take_exception())
                } else {
                    decref_if_heap(r);
                    Ok(())
                }
            }
        })
    }

    /// Runs `f` with `this` and `args` (borrowed) to its end on a pseudo-frame built at `top`,
    /// and returns the result (owned) or `EXCEPTION` with the exception pending. `top` is a slot
    /// at or above which nothing is live: the bottom of the stack for the host (`call`), the slot
    /// after a native function's arguments for `Cx::call`, which is how a native calls back into
    /// JS while the frames below it wait.
    ///
    /// ```text
    /// top[0]      the host closure: the pseudo-frame's callee, no `Proto`, so the unwinder stops
    /// top[1..3]   the pseudo-frame's links (never read)
    /// top[3]      R[0] = f; the result lands here
    /// top[4..6]   f's links
    /// top[6]      R[3] = this (f's register 0)
    /// top[7..]    the arguments
    /// ```
    ///
    /// The slots it writes may hold dead references of the frame below (by the frame rules
    /// everything above a call window is dead), which `set` releases. It leaves every one of them
    /// undefined, so the frame rules hold again when it returns.
    pub(crate) unsafe fn call_at(&mut self, top: *mut Value, f: Value, this: Value, args: &[Value]) -> Value {
        unsafe {
            #[cfg(feature = "profile")]
            crate::profile::count(&crate::profile::HOST);
            let n = args.len();
            // 255 is a rest parameter's count (`interp::REST`): a call instruction never passes
            // as many. More than that (`f.apply(null, bigArray)`) go as a spread call does: one
            // array in the first argument's place, which `CallSpread` unpacks.
            if n >= interp::REST as usize {
                for v in args {
                    incref_if_heap(*v);
                }
                let list = Value::object(crate::object::new_array(args.as_ptr(), n) as *const Header);
                self.host_code[0] = enc_abc(Op::CallSpread, 0, 1, 0);
                let r = self.run_at(top, self.host_code.as_ptr(), &[f, Value::UNDEFINED, Value::UNDEFINED, this, list]);
                decref(list);
                return r;
            }
            // C: the site is never made `CallH` (`interp::CALL_POLY`): it is written anew at each
            // call, whatever it calls.
            self.host_code[0] = enc_abc(Op::CallM, 0, n as u32, interp::CALL_POLY);
            let code = self.host_code.as_ptr();
            // The usual call has a few arguments: its window is built on the native stack.
            const SHORT: usize = 6;
            if n <= SHORT {
                let mut window = [Value::UNDEFINED; 4 + SHORT];
                window[0] = f;
                window[3] = this;
                window[4..4 + n].copy_from_slice(args);
                return self.run_at(top, code, &window[..4 + n]);
            }
            let mut window = Vec::with_capacity(4 + n);
            window.extend_from_slice(&[f, Value::UNDEFINED, Value::UNDEFINED, this]);
            window.extend_from_slice(args);
            self.run_at(top, code, &window)
        }
    }

    /// The run of a call or a `new` the host's own operation makes (`host_call`), from `run_at`:
    /// the callee `f` (the window's register the pseudo-frame's instruction names, its A) runs with
    /// the context it was made in current when that is another live one
    /// (`host::function_context`), the context before it put back after it. What runs below is
    /// JS's, not the host's: a call it makes keeps its context, until the host is entered again
    /// (`Vm::enter`). Here, out of line in `run_at`, and not in `call_at` or `Js::call`, which the
    /// property paths inline.
    #[cold]
    #[inline(never)]
    unsafe fn run_from_host(&mut self, st: St, f: Value) -> Value {
        let to = crate::host::context_of(f).filter(|&c| c != self.current && self.context_live(c));
        let back = self.current;
        self.host_call = false;
        if let Some(c) = to {
            self.switch(c);
        }
        let r = Value(run_st(st));
        if to.is_some() {
            self.switch(back);
        }
        self.host_call = true;
        r
    }

    /// Runs a frame that is already built above a pseudo-frame at `top` until it returns to the
    /// pseudo-frame: the result (owned) or `EXCEPTION`. A resumed generator's frame
    /// (`interp/generator.rs`): the caller checked the room and wrote `top[3..]` (the frame's
    /// callee slot, where its result lands, its links and its registers); `top[0..3]` are written
    /// here. `st` is the state at the frame's next instruction.
    pub(crate) unsafe fn run_frame(&mut self, top: *mut Value, st: interp::St) -> Value {
        unsafe {
            incref(self.host_closure);
            interp::set(top, self.host_closure);
            self.nesting += 1;
            let running = Running;
            let r = Value(run_st(st));
            running.end();
            self.nesting -= 1;
            // The frame released its registers when it returned, moved them out when it
            // yielded, and the unwinder released them when it threw.
            for j in 0..4 {
                let p = top.add(j);
                let x = *p;
                if x.is_heap() {
                    *p = Value::UNDEFINED;
                    decref(x);
                }
            }
            r
        }
    }

    /// Runs `code` on a pseudo-frame at `top` whose registers start as `window` (borrowed; the
    /// frame takes its own counts) until it halts: the result (owned) or `EXCEPTION`. What
    /// `call_at` and a nested `new` (`func::construct_at`) share: the checks of the native stack
    /// and of the register stack, and the cleanup. `code` raises to `host_code[2]` like any
    /// pseudo-frame (the unwinder sends it there).
    pub(crate) unsafe fn run_at(&mut self, top: *mut Value, code: *const u32, window: &[Value]) -> Value {
        unsafe {
            let room = (self.stack_end as usize - top as usize) / size_of::<Value>();
            if rt::stack_exhausted() || room < 3 + window.len() {
                return self.throw_range_error(error::STACK_OVERFLOW);
            }
            incref(self.host_closure);
            interp::set(top, self.host_closure);
            let base = top.add(3);
            for (i, v) in window.iter().enumerate() {
                incref_if_heap(*v);
                interp::set(base.add(i), *v);
            }
            self.nesting += 1;
            let st = St { pc: code, base, k: core::ptr::null(), vm: self };
            // The host's own call or `new`: the callee runs in its context.
            let running = Running;
            let r = if self.host_call { self.run_from_host(st, window[crate::opcode::a(*code)]) } else { Value(run_st(st)) };
            running.end();
            self.nesting -= 1;
            // A JS callee released its window (this and the arguments) when it returned or
            // unwound; a native one leaves them, and an exception leaves the callee in place.
            for j in 0..3 + window.len() {
                let p = top.add(j);
                let x = *p;
                if x.is_heap() {
                    *p = Value::UNDEFINED;
                    decref(x);
                }
            }
            r
        }
    }
}

/// Dropping the VM releases everything: what every module's slots hold, the prototype /
/// constructor cycles the engine made (`func::release`), then the modules (their functions'
/// constants), the strings the atom table made, the builtin prototypes and the host closure. What
/// stays allocated after it is a leak, which the `stats` build reports (a cycle the program made,
/// until there is a cycle collector). A closure that outlives it (in a cycle) is never called.
impl Drop for Vm {
    fn drop(&mut self) {
        // A broken VM's heap is not walked nor released: a run a panic left may have left a cell
        // half made. What it holds stays allocated, and so does its claim on the process
        // (`VM_LIVE`): no other VM is made over its runtime state.
        if is_broken() {
            return;
        }
        for m in self.modules.iter_mut() {
            for v in m.slots.iter_mut() {
                let old = core::mem::replace(v, Value::UNDEFINED);
                unsafe { decref_if_heap(old) };
            }
        }
        let e = self.take_exception();
        unsafe { decref_if_heap(e) };
        let nt = core::mem::replace(&mut self.new_target, Value::UNDEFINED);
        unsafe { decref_if_heap(nt) };
        let sent = core::mem::replace(&mut self.gen_value, Value::UNDEFINED);
        unsafe { decref_if_heap(sent) };
        for (_, args, _) in core::mem::take(&mut self.jobs) {
            for v in args {
                unsafe { decref_if_heap(v) };
            }
        }
        self.bridges.release(None);
        // The prototype / constructor cycles the engine made.
        crate::func::release();
        if let Some(forget) = unsafe { JIT_FORGET } {
            unsafe { forget(None) };
        }
        self.modules.clear();
        rt::release_atom_strings();
        crate::native::release_json_spare();
        self.release_contexts();
        // What the program left in cycles goes last: nothing holds it from outside any more.
        self.collect();
        let host = core::mem::replace(&mut self.host_closure, Value::UNDEFINED);
        unsafe { decref_if_heap(host) };
        VM_LIVE.store(false, Ordering::Relaxed);
    }
}

/// The compiled code a new closure of `p` gets: the function's once the JIT was asked for it;
/// while the JIT waits for calls (`JIT_WAIT`), the entry that counts them
/// (`interp::jit::lazy_entry`); the first time, the JIT's answer.
unsafe fn closure_entry(p: *mut Proto) -> Option<JitEntry> {
    unsafe {
        if (*p).jit_tried {
            return (*p).jit_entry;
        }
        #[cfg(feature = "jit")]
        if (*p).jit_wait != 0 {
            return Some(interp::jit::lazy_entry);
        }
        let (compile, wait) = (JIT_COMPILE, JIT_WAIT);
        let Some(compile) = compile else {
            (*p).jit_tried = true;
            return None;
        };
        match wait.map_or(0, |w| w(p)) {
            JIT_NEVER => {}
            #[cfg(feature = "jit")]
            n @ 1.. => {
                (*p).jit_wait = n;
                return Some(interp::jit::lazy_entry);
            }
            _ => (*p).jit_entry = compile(p),
        }
        (*p).jit_tried = true;
        (*p).jit_entry
    }
}

/// A closure of `p` created by the frame at `base`: it captures cells from that frame's
/// registers and from that frame's own closure. A register that still holds its variable's value
/// gets the variable's cell now, the value moved into it (`interp::base`, "Captured variables"):
/// every closure that captures it after this one shares that cell, and so does the frame.
pub(crate) unsafe fn new_closure(p: *mut Proto, base: *mut Value) -> Value {
    unsafe {
        let n = (*p).upvals.len();
        // A rest parameter's count is `REST`, which sends every call through the cold path.
        let nparams = if (*p).rest { interp::REST } else { (*p).nparams };
        let v = new_closure_raw((*p).code.as_mut_ptr(), (*p).frame_constants(), nparams, (*p).nregs, n, p);
        let entry = closure_entry(p);
        (*v.ptr::<Closure>()).entry = entry;
        (*v.ptr::<Closure>()).direct = entry.or((*p).jit_callee);
        // A generator or async function inherits from its kind's prototype
        // (%GeneratorFunction.prototype%, ...), which the realm keeps as long as the VM.
        if (*p).flags & (crate::func::GENERATOR | crate::func::ASYNC) != 0 {
            let shape = crate::realm::function_shape_for((*p).flags);
            if !shape.is_null() {
                (*v.ptr::<Obj>()).shape = shape;
            }
            // A generator function's own `prototype` is made with it, not on first need: the
            // prototype it inherits from has a `prototype` of its own, which a lookup (and a
            // cache) would find first.
            if (*p).flags & crate::func::GENERATOR != 0 {
                decref_if_heap(crate::func::make_prototype(v.ptr()));
            }
        }
        let up = upvalues(v.ptr::<Closure>());
        for (j, (from_reg, index)) in (*p).upvals.iter().enumerate() {
            let cell = if *from_reg {
                let r = base.add(*index as usize);
                if !(*r).is_cell() {
                    *r = interp::boxed(*r);
                }
                *r
            } else {
                *upvalues((*base.sub(3)).ptr::<Closure>()).add(*index as usize)
            };
            incref(cell);
            *up.add(j) = cell;
        }
        v
    }
}

fn new_closure_raw(code: *const u32, k: *const Value, nparams: u8, nregs: u8, nup: usize, proto: *const Proto) -> Value {
    // The count lives in a header byte, which is also how the release finds the cell's size.
    // The compiler refuses more (a compile error), and so does the verifier.
    if nup > u8::MAX as usize {
        internal_error("internal error: a function that captures more than 255 variables");
    }
    unsafe {
        let c = rt::alloc_cell(CLOSURE_HEAD + 8 * nup) as *mut Closure;
        c.write(Closure {
            obj: Obj {
                hdr: Header { rc: 1, kind: KIND_CLOSURE, a: nparams, b: nregs, c: nup as u8 },
                shape: (*rt::rt()).function_shape,
            },
            extra: core::ptr::null_mut(),
            code,
            k,
            proto,
            entry: None,
            direct: None,
        });
        Value::object(c as *const Header)
    }
}

/// A native function named `name` whose `length` is `arity`.
pub(crate) fn new_native(name: &str, f: NativeFn, arity: u8) -> Value {
    new_constructor(name, f, arity, Value::UNDEFINED)
}

/// A native function with a prototype (borrowed; the function takes a count): a constructor.
pub(crate) fn new_constructor(name: &str, f: NativeFn, arity: u8, prototype: Value) -> Value {
    unsafe {
        incref_if_heap(prototype);
        let n = rt::alloc(size_of::<Native>()) as *mut Native;
        n.write(Native {
            obj: Obj {
                hdr: Header { rc: 1, kind: KIND_NATIVE, a: arity, b: 0, c: 0 },
                shape: (*rt::rt()).function_shape,
            },
            extra: core::ptr::null_mut(),
            f,
            name: intern(name),
            prototype,
            host: core::ptr::null_mut(),
        });
        Value::object(n as *const Header)
    }
}

/// An object with these properties, inheriting from `Object.prototype`; takes ownership of the
/// values.
pub(crate) fn new_object(props: &[(&str, Value)]) -> Value {
    new_object_proto(unsafe { (*rt::rt()).object_proto }, props)
}

/// An object with this prototype (not counted: shapes hold prototypes that outlive them) and
/// these properties; takes ownership of the values.
pub(crate) fn new_object_proto(proto: *mut Obj, props: &[(&str, Value)]) -> Value {
    unsafe {
        let keys: Vec<u32> = props.iter().map(|(k, _)| intern(k)).collect();
        let o = rt::alloc_cell(OBJECT_HEAD + 8 * props.len()) as *mut Object;
        o.write(Object {
            obj: Obj { hdr: Header { rc: 1, kind: KIND_OBJECT, a: 0, b: 0, c: 0 }, shape: object_shape(proto, &keys) },
            extra: core::ptr::null_mut(),
        });
        for (i, (_, v)) in props.iter().enumerate() {
            *inline_slots(o).add(i) = *v;
        }
        Value::object(o as *const Header)
    }
}

// ---------------------------------------------------------------------------------------------
// Internal errors
//
// Nothing a program does ends the process or panics: it is an exception (`error.rs`). What is
// left is the engine's own bug, or a host that broke a rule of the embedding API that the API
// cannot express (a context used after nothing of it was left, a bytecode instruction the verifier
// should have refused): `internal_error`, a Rust panic, which a host built with `panic =
// "unwind"` can catch at its call into the engine, and which aborts across the C API (no unwinding
// passes `extern "C"`). A panic that leaves an interpreter run (an internal error, or any other
// panic of the engine's own code: an `expect` of a builtin's) leaves that run's frames behind,
// with their counts, and the VM in the middle of what it did: from then on the engine is broken
// (`BROKEN`). Every entry into it panics, dropping the VM frees nothing (`Vm::drop`), and no other
// VM can be made in the process: its runtime state is the broken one's. A host that must go on
// runs nothing of the engine again (a game reports the bug and exits; a server restarts the
// process).

/// The engine is broken: an internal error happened, or a panic left an interpreter run.
static BROKEN: AtomicBool = AtomicBool::new(false);

/// Whether the engine is broken (`BROKEN`): an internal error happened in this process.
pub fn is_broken() -> bool {
    BROKEN.load(Ordering::Relaxed)
}

/// An internal error: the engine is broken from now on (`BROKEN`), and this panics with `msg`.
#[cold]
#[inline(never)]
#[track_caller]
pub fn internal_error(msg: &str) -> ! {
    BROKEN.store(true, Ordering::Relaxed);
    panic!("{msg}")
}

/// What every entry into the VM asks first: a panic when the engine is broken.
#[inline(always)]
pub(crate) fn check_broken() {
    if BROKEN.load(Ordering::Relaxed) {
        refuse_broken();
    }
}

#[cold]
#[inline(never)]
#[track_caller]
fn refuse_broken() -> ! {
    panic!("the engine was left broken by an internal error (a bug of the engine's): it cannot be used again in this process")
}

/// Held while an interpreter run is in progress (`run_at`, `run_frame`, `run_job`): dropped only
/// when a panic unwinds the run, which then marks the engine broken (`BROKEN`). A run that
/// returns forgets it, so it costs nothing (and with `panic = "abort"` it is never dropped).
pub(crate) struct Running;

impl Running {
    #[inline(always)]
    pub(crate) fn end(self) {
        core::mem::forget(self);
    }
}

impl Drop for Running {
    #[cold]
    fn drop(&mut self) {
        BROKEN.store(true, Ordering::Relaxed);
    }
}

// ---------------------------------------------------------------------------------------------
// Out of memory
//
// A request whose size a program chose (a buffer, an array's elements growing, a string built or
// joined) asks the system in a way that can fail, and its failure is the RangeError JS engines
// raise ("Array buffer allocation failed", "Invalid string length", `object::Grow::Memory`): the
// operation is left undone and the program may catch it. Everything else the engine allocates is
// small and in the middle of an operation (a cell of the heap's pages, an object's slots, a shape,
// a block of elements of a size class), where no exception can be raised without leaving the
// operation half done: that failure is `out_of_memory`, the host's handler and then the end of
// the process, as for Rust's own allocations (and for those the builtins make through Rust's
// collections, which fail as Rust's do: `std::alloc::handle_alloc_error`).

/// The host's handler (`set_out_of_memory_handler`), a `fn(usize)`; null for none.
static OUT_OF_MEMORY: AtomicPtr<()> = AtomicPtr::new(core::ptr::null_mut());

/// Sets the function the engine calls when the system refuses it memory it cannot go on without
/// (`out_of_memory`), with the size of the request in bytes; `None` removes it. One for the
/// process, as the engine is. It runs on the thread that allocated, in the middle of the
/// engine's operation: it must not enter the engine, and it should not allocate much. It may
/// report, save the host's own state and end the process its way (`std::process::exit`); when it
/// returns, or panics, the process aborts.
pub fn set_out_of_memory_handler(handler: Option<fn(usize)>) {
    OUT_OF_MEMORY.store(handler.map_or(core::ptr::null_mut(), |f| f as *mut ()), Ordering::Release);
}

/// The system refused `bytes` the engine cannot go on without: the host's handler
/// (`set_out_of_memory_handler`), then the process ends as on Rust's own allocation failure
/// (`std::alloc::handle_alloc_error`: an alloc error hook the host set, else a message and an
/// abort). Never unwinds: the operation that asked is half done.
#[cold]
#[inline(never)]
pub fn out_of_memory(bytes: usize) -> ! {
    let p = OUT_OF_MEMORY.load(Ordering::Acquire);
    if !p.is_null() {
        // SAFETY: only `set_out_of_memory_handler` stores here, a `fn(usize)`.
        let f = unsafe { core::mem::transmute::<*mut (), fn(usize)>(p) };
        if std::panic::catch_unwind(move || f(bytes)).is_err() {
            std::process::abort();
        }
    }
    std::alloc::handle_alloc_error(std::alloc::Layout::from_size_align(bytes.max(1), 8).unwrap_or(std::alloc::Layout::new::<u64>()))
}

/// A run of the interpreter from `st`; a measuring build notes which function runs (`profile.rs`).
#[inline(always)]
fn run_st(st: St) -> u64 {
    #[cfg(feature = "profile")]
    return unsafe { crate::profile::run(st.base, || interp::run(st)) };
    #[cfg(not(feature = "profile"))]
    interp::run(st)
}
