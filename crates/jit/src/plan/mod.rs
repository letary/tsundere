//! What compiled code executes of a function, and the representation of every register at each
//! block's entry.
//!
//! (In files: this one has the plan's types, `analyze` and the representations' dataflow (`step`);
//! `classify.rs` what each instruction is, `policy.rs` what is compiled and when, `liveness.rs`
//! the register sets and liveness, `sites.rs` what the plan finds at its call sites.)
//!
//! Compiled code runs from pc 0 until it leaves (see the crate header): the code it covers is
//! what is reachable from pc 0 without passing an instruction it leaves at. Those instructions
//! (`Class::Exit`, and the returns) end their block and have no successor. Every other
//! instruction is executed: typed and simple ones inline, property and element accesses with an
//! inline fast path, calls and allocations through the VM (`tsundere_core::interp::jit`), and any
//! other instruction whose handler stays on its frame through that handler (a step).
//!
//! # Representations
//!
//! A register is an SSA variable, in one of these representations at any instruction ([`Rep`]):
//!
//! - `Frame`: the frame holds its value; compiled code has not read it since it was written there.
//! - `Loaded`: the same value, also read into the boxed variable.
//! - `Int` (an `i32`), `Float` (an `f64`), `Boxed` (an `i64` holding the `Value` bits of a number
//!   or a primitive): written by compiled code; the frame slot is stale (it holds an older value,
//!   which the frame still owns) until a store.
//!
//! A heap value is never `Boxed`: compiled code writes every value that may be one to the frame at
//! once, with its count (`Loaded`), as the interpreter's `set` would. So every heap value compiled
//! code holds is held by the frame too, and a call into the VM may run anything (JS, the cycle
//! collector) while compiled code waits: what the frame does not hold is numbers and primitives.
//!
//! At a join, equal representations stay; `Frame` and `Loaded` meet at `Loaded` (the `Frame` edge
//! loads); a frame representation and a compiled one meet at `Loaded` (the compiled edge stores);
//! two compiled ones at `Boxed` (the edges box); a register an edge did not write takes the other
//! edge's representation (`join_reg`). Boxing is never lossy, so this keeps the
//! interpreter's exact behaviour. A typed read converts exactly as the interpreter does
//! (`as_double` = bitcast, `as_int` = the low 32 bits).
//!
//! # Stores before the VM runs an instruction
//!
//! A step, a call and the slow path of an access read their operands from the frame: before one,
//! compiled code stores the registers the instruction reads or writes that the frame does not hold
//! (`Effects`); their representations do not change (a stored compiled register is still exact in
//! SSA). After it, what the instruction writes is `Frame`. An instruction whose registers are not
//! listed (`Effects::all`) stores everything first and leaves everything `Frame`.
//!
//! # What is refused
//!
//! Bytecode that breaks the typed opcodes' contract keeps the function in the interpreter: a
//! typed register read on a path where nothing wrote it (only `this` and the parameters arrive in
//! the frame; any other register holds a stale value there), an `Int` read by a `..F` opcode or a
//! `Float` by a `..W` one, a `..F` constant that is not a double. So does a function in which no
//! typed opcode is reachable: compiling it gains nothing.

use tsundere_core::Value;
use tsundere_core::interp::OP_NAMES;
use tsundere_core::interp::jit::{Elem, steppable};
use tsundere_core::opcode::{self, Aux, Op};
use tsundere_core::vm::{Proto, Ty};
use std::collections::HashMap;

mod classify;
mod fields;
mod liveness;
mod policy;
mod sites;

pub use self::classify::*;
pub use self::fields::{Field, Pooled};
pub use self::liveness::*;
pub use self::policy::*;
use self::sites::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rep {
    Frame,
    Loaded,
    Int,
    Float,
    Boxed,
}

impl Rep {
    /// The frame holds the current value: an exit stores nothing for it.
    pub fn in_frame(self) -> bool {
        matches!(self, Rep::Frame | Rep::Loaded)
    }
}

fn join(a: Rep, b: Rep) -> Rep {
    match (a, b) {
        _ if a == b => a,
        _ if a.in_frame() || b.in_frame() => Rep::Loaded,
        _ => Rep::Boxed,
    }
}

/// A register no path to one edge has written (`some` false there) takes the other edge's
/// representation: on that edge nothing reads it before writing it (the verifier's rule for
/// every register but `this` and the parameters), so the edge gives it a zero of that
/// representation, and the stale value the frame holds there is released at the next store
/// instead of later. Where both have, the representations join; where neither has, an edge that
/// never touched it gives way to the other.
fn join_reg(a: Rep, a_some: bool, b: Rep, b_some: bool) -> Rep {
    match (a_some, b_some) {
        (true, false) => a,
        (false, true) => b,
        (false, false) if a == Rep::Frame => b,
        (false, false) if b == Rep::Frame => a,
        _ => join(a, b),
    }
}

/// The dataflow state at an instruction: each register's representation, whether every path to
/// here wrote it (or it arrived in the frame: `this` and the parameters), and whether some path
/// did.
#[derive(Clone, PartialEq)]
pub struct State {
    pub rep: Vec<Rep>,
    pub init: Vec<bool>,
    pub some: Vec<bool>,
}

impl State {
    fn join(&self, o: &State) -> State {
        State {
            rep: (0..self.rep.len()).map(|r| join_reg(self.rep[r], self.some[r], o.rep[r], o.some[r])).collect(),
            init: self.init.iter().zip(&o.init).map(|(a, b)| *a && *b).collect(),
            some: self.some.iter().zip(&o.some).map(|(a, b)| *a || *b).collect(),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum FOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
}

#[derive(Clone, Copy, PartialEq)]
pub enum WOp {
    /// `AddIW` / `SubIW`: a loop counter step the compiler proved; an overflow is the
    /// interpreter's error, so compiled code leaves there.
    AddChecked,
    SubChecked,
    AddWrap,
    SubWrap,
    MulWrap,
    /// The results of these two are doubles.
    Div,
    UShr,
    And,
    Or,
    Xor,
    Shl,
    Shr,
}

/// The right operand of an arithmetic opcode: R[C], K[C] or the signed immediate C.
#[derive(Clone, Copy, PartialEq)]
pub enum Rhs {
    Reg,
    K,
    Imm,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Cc {
    Lt,
    Le,
    Eq,
}

/// A compare-and-jump: `x = R[A]`, `y = R[B]` or `K[B]`; jump when `cc(x, y)` (`swap`:
/// `cc(y, x)`), negated when `neg`.
#[derive(Clone, Copy, PartialEq)]
pub struct Jcc {
    pub cc: Cc,
    pub k: bool,
    pub swap: bool,
    pub neg: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub enum AOp {
    Add,
    Sub,
    Mul,
    Div,
}

/// A `Math` function compiled code computes itself where its call's callee is that builtin
/// (`Plan::intrinsics`): exactly what the builtin computes (`builtins/math.rs`).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum MathFn {
    Sqrt,
    Abs,
    Floor,
    Ceil,
    Trunc,
    Round,
    Sign,
    Min,
    Max,
    /// The builtin's own function (`libm`'s), called.
    Sin,
    Cos,
}

impl MathFn {
    fn of(name: &str) -> Option<MathFn> {
        Some(match name {
            "sqrt" => MathFn::Sqrt,
            "abs" => MathFn::Abs,
            "floor" => MathFn::Floor,
            "ceil" => MathFn::Ceil,
            "trunc" => MathFn::Trunc,
            "round" => MathFn::Round,
            "sign" => MathFn::Sign,
            "min" => MathFn::Min,
            "max" => MathFn::Max,
            "sin" => MathFn::Sin,
            "cos" => MathFn::Cos,
            _ => return None,
        })
    }

    /// Whether a call of `Math`'s function `name` with `args` arguments is one compiled code
    /// computes itself (`Plan::intrinsics`).
    pub fn has(name: &str, args: usize) -> bool {
        MathFn::of(name).is_some_and(|f| f.arity() == args)
    }

    /// The arguments it takes as an intrinsic (`min` and `max` of two only).
    pub fn arity(self) -> usize {
        if matches!(self, MathFn::Min | MathFn::Max) { 2 } else { 1 }
    }
}

/// A call compiled code may compute itself: the function, and the builtin's `Native::f` its
/// callee must have.
#[derive(Clone, Copy)]
pub struct Intrinsic {
    pub f: MathFn,
    pub native: usize,
}

/// A call compiled code may make itself, entering the callee's compiled code with no call of the
/// VM (codegen, `call_up`): `Call` / `CallM` / `CallT` with no `Math` function or typed array's
/// builtin to try first. `callee`: the typed function the call calls (`Proto::sig`): `CallT`'s, or
/// a `Call`'s whose callee was read in the same block from the module slot that holds it
/// (`SlotTy::Fn`, which the verifier proves holds a closure of that function or undefined); `ret`
/// its result's type. For any other call the callee is tested against what the site entered last.
#[derive(Clone, Copy, Debug)]
pub struct Direct {
    pub callee: Option<*mut Proto>,
    pub ret: Ty,
    /// The host function a `Call`'s callee is when the block read it last from an import's slot
    /// (`SlotTy::Host`): the slot holds it or undefined, so its fast entry is called with one
    /// test (codegen, `call_up`).
    pub host: Option<tsundere_core::interp::jit::HostTarget>,
}

/// A call of a typed array's builtin compiled code makes in a form of its own (`Plan::natives`):
/// only a hint, from the name the callee was read as or the value its module slot holds when the
/// function is compiled; at run time the callee must have the builtin's `Native::f`, and the
/// operands be what the VM's lean form takes, or the call is made.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum NativeCall {
    /// `X.from(x)` (`CallM`, one argument): `%TypedArray%.from` (its `Native::f` the first) or
    /// `Array.from` (the second), whichever the callee is.
    From(usize, usize),
    /// `t.set(x)` (`CallM`, one argument): `%TypedArray%.prototype.set`.
    Set(usize),
    /// `new T(n)` (`NewSelf`, one argument) of a typed array's constructor (its `Native::f`), with
    /// `n` when a `LoadI` of the block gives it.
    NewTyped { f: usize, elem: Elem, len: Option<i32> },
}

/// The kind of value a guarded access reads or writes: a double, an int32, any value.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    F,
    W,
    V,
}

impl Kind {
    /// The representation of what it reads.
    fn rep(self) -> Rep {
        match self {
            Kind::F => Rep::Float,
            Kind::W => Rep::Int,
            Kind::V => Rep::Loaded,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Class {
    /// `R[A] = R[B] op rhs`, doubles.
    F(FOp, Rhs),
    /// `R[A] = R[B] op rhs`, int32 operands.
    W(WOp, Rhs),
    /// `WToF A B`: the int32 R[B] as a double.
    WToF,
    /// The gates `f64(x)` / `i32(x)`: R[B] may be anything.
    ToF64,
    ToI32,
    JF(Jcc),
    JW(Jcc),
    Jmp,
    Move,
    LoadI,
    /// `LoadK` of a number.
    LoadK,
    /// `LoadK` of a heap constant (a string, a BigInt) or a primitive.
    LoadKRef,
    LoadPrim,
    Ret,
    /// `RetUndef`: a return that reads no register.
    RetUndef,
    GetMod,
    SetMod,
    GetUp,
    SetUp,
    GetCell,
    SetCell,
    /// `JmpIf` / `JmpIfNot` (`neg`).
    Truthy { neg: bool },
    /// `JmpNil` / `JmpNotNil` (`neg`).
    Nil { neg: bool },
    /// `JTypeOf` / `JNTypeOf` (`neg`): a test of the value's tag (and of an object's kind).
    TypeIs { neg: bool },
    /// `JEq` / `JNe` (`neg`) on any values, `JEqK` / `JNeK` (`k`).
    Eq { k: bool, neg: bool },
    NewEnd,
    /// A named read or write and their cached forms.
    GetProp,
    SetProp,
    /// `GetFieldF` / `W` / `V`, `SetFieldF` / `W`: the guard inline, the slow path a step.
    GetField(Kind),
    SetField(Kind),
    /// `GetElemF` / `W` / `V`, `SetElemF` / `W`: the guard inline, exact; the miss a jump.
    GetDense(Kind),
    SetDense(Kind),
    /// `GetTypedF` / `W`, `SetTypedF` / `W`.
    GetTyped(Kind),
    SetTyped(Kind),
    /// `GetLenW`.
    LenW,
    /// `GetFieldNF` / `GetFieldNW` (`int`): the guard inline, the slow path a step, a double after.
    GetFieldNum { int: bool },
    /// `MathF`: a function compiled code computes itself (`intrinsics`) is not computed there: it
    /// goes on to the call as written, whose callee it knows by its function, so the jump is
    /// never taken. Any other is the VM's `math_f` on the arguments as values: a number in R[A]
    /// and the jump, else the call as written.
    MathF,
    /// `StrCodeAt`: the receiver and the index given to the VM's `str_code_at` as values (it runs
    /// no code and reads no frame); the unit an int32 on the jump's edge, else the call as written.
    StrCode,
    /// `GetPropN`: the cached shape and a number in the slot inline, the slow path a step, a
    /// double after.
    GetPropNum,
    /// `GetFieldD` / `SetFieldD`: a declared field of any kind, read or written as a value. In a
    /// field group (`fields.rs`: alone, a group of one), the group's proof inline and compiled code
    /// leaving where it fails, the handler's slow path never compiled; outside one, the cached
    /// shape inline and the handler as a step.
    GetFieldD,
    SetFieldD,
    /// `GetNumF` / `W` (`int`), with a small index in C (`imm`).
    GetNum { int: bool, imm: bool },
    /// `GetNumsF`: a dense `f64[]` array's or a typed array's elements inline, one test for all,
    /// the slow path a step.
    GetNums,
    /// `GetElems`: an array's without holes or a typed array's elements inline, one test for all,
    /// the slow path a step.
    GetElems,
    /// `SetNumF` / `SetNumW` (`int`): a typed value into a dense or typed array (or an ordinary
    /// one) inline, the slow path a step.
    SetNum { int: bool },
    /// `GetElem` / `GetElemI` (`imm`), `SetElem`.
    GetElem { imm: bool },
    SetElem,
    /// `Add` / `Sub` / `Mul` on any values (with a constant, a small immediate): numbers inline,
    /// anything else through the handler.
    Arith(AOp, Rhs),
    /// `-x` on any value.
    Neg,
    /// `JLt` / `JLe` / `JNLt` / `JNLe` on any values (`JGtK x k` is `k < x`): numbers inline.
    Cmp(Jcc),
    /// `NewArr`, `NewObj`: the array or the object made inline (a cell off the heap's free list),
    /// its values moved in; the VM makes it when the list is empty.
    NewArr,
    NewObj,
    /// `NewArrK`: an array of the function's template made inline.
    NewArrK,
    /// `NewTarget A C`: the new target the VM holds for this frame's first instruction.
    NewTarget,
    /// `TypeOf A B`.
    TypeOf,
    /// `GetGlobal A C`: the VM's lookup (`vmj::get_global`), called with no step around it.
    GetGlobal,
    /// `JLooseEq` / `JLooseNe` (`neg`): primitives inline, an object through the handler.
    LooseEq { neg: bool },
    /// `ToDense`: an array of the kind already is left as it is, inline.
    ToDense,
    /// `Call` / `CallM`.
    Call,
    /// `New` / `NewSelf`.
    New,
    /// `NewStruct`: the instance made and its fields stored inline (the VM when its cache is
    /// empty); the miss a jump.
    NewStruct,
    /// `GuardFn`: an inlined method's guard, inline (R[A] a closure of the function it names);
    /// the miss a jump, both edges with the state as it was.
    GuardFn,
    /// `CallI`: a host function the module imports, called with its `n` arguments in their
    /// representations, its result in `rep`'s (`imports::Rep`'s number): the function's fast entry
    /// from compiled code (codegen, `call_import`).
    CallI { n: u8, rep: u8 },
    /// Any other instruction whose handler stays on its frame: run through it.
    Step,
    /// Anything else: compiled code leaves before it.
    Exit,
}

impl Class {
    /// The opcodes that make compiling a function worth it.
    fn typed(self) -> bool {
        matches!(
            self,
            Class::F(..)
                | Class::W(..)
                | Class::WToF
                | Class::ToF64
                | Class::ToI32
                | Class::JF(_)
                | Class::JW(_)
                | Class::GetField(Kind::F | Kind::W)
                | Class::SetField(_)
                | Class::GetDense(Kind::F | Kind::W)
                | Class::SetDense(_)
                | Class::GetTyped(_)
                | Class::SetTyped(_)
                | Class::LenW
                | Class::GetNum { .. }
                | Class::GetNums
                | Class::GetFieldNum { .. }
                | Class::GetPropNum
                | Class::SetNum { .. }
                | Class::CallI { .. }
                | Class::StrCode
                // A declared field's access: a load at a slot its group proved, where an untyped
                // read is a site's cache read from the code at run time (docs/jit.md, "Code size").
                | Class::GetFieldD
                | Class::SetFieldD
        )
    }
}





pub struct Ins {
    pub pc: usize,
    pub w: u32,
    pub class: Class,
    /// The jump target (pc) of a jump, a conditional jump, a guarded access's miss, a step's.
    pub target: Option<usize>,
    /// A call of a typed function (`Plan::direct`): the type of its result, which R[A] holds after
    /// it in that representation (a double, an int32) instead of the frame's.
    pub call_ret: Option<Ty>,
}


impl Ins {
    pub fn a(&self) -> usize {
        opcode::a(self.w)
    }
    pub fn b(&self) -> usize {
        opcode::b(self.w)
    }
    pub fn c(&self) -> usize {
        opcode::c(self.w)
    }
    pub fn op(&self) -> Op {
        opcode::op_of(self.w)
    }
    pub fn name(&self) -> &'static str {
        OP_NAMES[self.op() as usize]
    }
    /// The pc after it.
    pub fn next(&self) -> usize {
        self.pc + opcode::len(self.op())
    }
    fn ends_block(&self) -> bool {
        matches!(self.class, Class::Jmp | Class::Ret | Class::RetUndef | Class::Exit) || self.target.is_some()
    }
    /// Compiled code goes on to the next instruction (it may also jump).
    fn falls(&self) -> bool {
        !matches!(self.class, Class::Jmp | Class::Ret | Class::RetUndef | Class::Exit)
    }
}


/// The code compiled code covers, cut into blocks, with the state at each block's entry.
pub struct Plan {
    /// Reachable instructions in pc order.
    pub ins: Vec<Ins>,
    /// `ins` index of each block's first instruction, ascending; block 0 starts at pc 0.
    pub starts: Vec<usize>,
    /// Block of a jump target or fall-through pc.
    pub block_at: HashMap<usize, usize>,
    pub entry: State,
    pub block_in: Vec<State>,
    /// The registers live before each instruction (`liveness`), by pc.
    pub live: HashMap<usize, Regs>,
    /// The calls of a `Math` function compiled code computes itself, by pc.
    pub intrinsics: HashMap<usize, Intrinsic>,
    /// The calls of typed arrays' builtins made in a form of their own (`natives`), by pc.
    pub natives: HashMap<usize, NativeCall>,
    /// The calls compiled code makes itself (`Direct`), by pc.
    pub direct: HashMap<usize, Direct>,
    /// The registers whose typed array, if they hold one, compiled code tests once, at its entry
    /// (`invariant_receivers`).
    pub invariant: Vec<usize>,
    /// Whether compiled code makes its returns itself (`JIT_DONE`: not a function with a rest
    /// parameter, a generator or an async function), and the registers it releases there: `this`,
    /// the parameters, and every register an instruction it executes may leave a heap value in
    /// (`heap_regs`).
    pub own_ret: bool,
    pub heap: Regs,
    /// The typed field accesses one proof serves (`fields.rs`): what each is to its group, by pc,
    /// and each group's fields.
    pub pooled: HashMap<usize, Pooled>,
    pub groups: Vec<Vec<Field>>,
}

impl Plan {
    pub fn range(&self, bi: usize) -> std::ops::Range<usize> {
        self.starts[bi]..self.starts.get(bi + 1).copied().unwrap_or(self.ins.len())
    }

    /// The block's last instruction.
    pub fn last(&self, bi: usize) -> &Ins {
        &self.ins[self.range(bi).end - 1]
    }

    /// Successor blocks of block `bi`: the fall-through (if any), then the jump target (if any).
    pub fn succs(&self, bi: usize) -> (Option<usize>, Option<usize>) {
        let last = self.last(bi);
        let fall = last.falls().then(|| self.block_at[&last.next()]);
        let jump = last.target.map(|t| self.block_at[&t]);
        (fall, jump)
    }

    pub fn ends_block(&self, n: usize) -> bool {
        self.ins[n].ends_block()
    }

    /// Where compiled code can leave, for the log: `pc:Op`, with the reason for the ones that
    /// leave only on a condition; and how many instructions it runs through the VM's handlers.
    pub fn exits(&self, fuel: bool) -> String {
        let mut out = Vec::new();
        let mut steps: HashMap<&str, usize> = HashMap::new();
        let mut calls = 0;
        for i in &self.ins {
            let why = match i.class {
                Class::Ret | Class::RetUndef | Class::Exit => "",
                Class::W(WOp::AddChecked | WOp::SubChecked, _) => " on overflow",
                // Each also leaves when the native stack is low.
                Class::Call | Class::New | Class::CallI { .. } => {
                    calls += 1;
                    continue;
                }
                Class::Step => {
                    *steps.entry(i.name()).or_default() += 1;
                    continue;
                }
                _ => continue,
            };
            out.push(format!("{}:{}{why}", i.pc, i.name()));
        }
        if calls > 0 {
            out.push(format!("{calls} calls when the native stack is low"));
        }
        if fuel {
            out.push("any instruction (fuel)".to_string());
        }
        let mut steps: Vec<_> = steps.into_iter().collect();
        steps.sort();
        let steps: Vec<String> = steps.into_iter().map(|(n, k)| if k > 1 { format!("{n} x{k}") } else { n.to_string() }).collect();
        format!("{}; steps: {}", out.join(", "), if steps.is_empty() { "none".to_string() } else { steps.join(", ") })
    }

    /// Instructions by class, for the log: typed, inline, through the VM (steps, calls, slow
    /// paths only), exits.
    pub fn counts(&self) -> (usize, usize) {
        let typed = self.ins.iter().filter(|i| i.class.typed()).count();
        (typed, self.ins.len())
    }
}







thread_local! {
    /// The function `compile_callee` compiles now: `analyze` takes it whatever its typed share.
    pub static FORCED: std::cell::Cell<*const Proto> = const { std::cell::Cell::new(std::ptr::null()) };
}


/// The most instructions a typed function compiled whatever its typed share has (`analyze`).
const SMALL_TYPED: usize = 24;

/// Whether the miss of a guarded instruction of this class is left to the interpreter.
///
/// The guard of a `GetField*` or a `NewStruct` tests what the source declares (the value is the
/// struct, the class is the one the module made), and its miss is the access as written: generic
/// code, a copy of every guarded expression of the function, which a program that keeps its
/// declarations never runs. Compiled, a generic instruction is some 400 bytes of machine code. So
/// compiled code leaves at the miss, and the interpreter runs the rest of that call: about as fast
/// as that code ran compiled, since it has no typed instruction. The misses of element accesses
/// (a hole, an index past the end) are part of what a correct program does, and stay compiled.
/// `TSUN_DERE_COLD=0` compiles these too (to price them).
fn cold(class: Class) -> bool {
    matches!(class, Class::GetField(_) | Class::NewStruct) && std::env::var_os("TSUN_DERE_COLD").is_none_or(|v| v != "0")
}

pub fn analyze(p: &Proto) -> Result<Plan, String> {
    let code = &p.code;
    let nregs = p.nregs as usize;
    // Reachable instructions, from pc 0.
    let mut found: HashMap<usize, Ins> = HashMap::new();
    let mut leaders = vec![0usize];
    let mut work = vec![0usize];
    // The misses left to the interpreter (`cold`), which the walk does not follow.
    let mut misses: Vec<usize> = Vec::new();
    while let Some(pc) = work.pop() {
        if found.contains_key(&pc) {
            continue;
        }
        let Some(&w) = code.get(pc) else { return Err(format!("control reaches pc {pc}, past the end")) };
        // A site the interpreter quickened is planned as its generic form (`opcode::generic`).
        let w = opcode::generic(w);
        let op = opcode::op_of(w);
        let class = match classify(w, p) {
            // The result's representation is the mode word's (its signature's, or any value).
            Class::CallI { n, .. } => Class::CallI { n, rep: (code.get(pc + 1).copied().unwrap_or(0) >> 8) as u8 },
            c => c,
        };
        let mut target = None;
        if !matches!(class, Class::Exit | Class::Ret | Class::RetUndef) {
            target = jump_target(code, pc, op)?;
        }
        let ins = Ins { pc, w, class, target, call_ret: None };
        if let Some(t) = target {
            leaders.push(t);
            if cold(class) { misses.push(t) } else { work.push(t) }
        }
        if ins.falls() {
            let next = ins.next();
            if target.is_some() {
                leaders.push(next);
            }
            work.push(next);
        }
        found.insert(pc, ins);
    }
    // A miss no other path reaches is one block that leaves: every guard of the expression jumps
    // to it, so its registers are stored once.
    for pc in misses {
        let Some(&w) = code.get(pc) else { return Err(format!("control reaches pc {pc}, past the end")) };
        let w = opcode::generic(w);
        found.entry(pc).or_insert(Ins { pc, w, class: Class::Exit, target: None, call_ret: None });
    }
    let mut ins: Vec<Ins> = found.into_values().collect();
    ins.sort_by_key(|i| i.pc);
    // What is worth compiling: typed code, a tenth of what compiled code would run at least. Code
    // without types runs about as fast compiled as interpreted (its instructions are calls into
    // the VM, or inline paths that do what the handlers do), and costs compile time and memory
    // (`TSUN_DERE_ALL=1` compiles every function: what the `jit-all` executors test).
    // A constructor of a class with typed fields (`typed_class`) counts its stores (`this.x =
    // ...`: converting writes into a typed layout's slots, `SetPropNum`, inline in compiled code)
    // and its fields' definitions (`DefField`, `InitFields`, inline too) as typed: a constructor
    // that mostly stores its fields is compiled. (`Mat4`'s, which copies its source, took 13 ns
    // more compiled when its calls and returns went through the VM, and 7 ns less since they are
    // made in compiled code; a constructor that does much else stays interpreted.)
    let stores = if typed_class(p) { ins.iter().filter(|i| i.class == Class::SetProp || matches!(i.op(), Op::DefField | Op::InitFields)).count() } else { 0 };
    // A `NewStruct` counts too: compiled code makes the instance inline, where the interpreter
    // dispatches its handler (its miss's `new` as written is code no hit path runs).
    let news = ins.iter().filter(|i| i.class == Class::NewStruct).count();
    // A `GetNumsF` or a `GetElems` is the reads it stands for.
    let runs: usize = ins.iter().filter(|i| matches!(i.class, Class::GetNums | Class::GetElems)).map(|i| i.c() >> 4).sum();
    let typed = ins.iter().filter(|i| i.class.typed()).count() + stores + news + runs;
    // A small typed function (`Proto::sig`) is compiled whatever it does: its callers are typed code, which calls it
    // directly when both are compiled (codegen, "Direct calls"), where a call into an
    // interpreted callee is a nested run of the interpreter (`return 1.5` of an `f64` function:
    // 220 instructions a call from a compiled loop, against 30 or so). So is a small function that
    // makes an instance (a `NewStruct`), whatever its parameters say: a vector's `sub(a: Vec3, b:
    // Vec3)` is called from typed code too, which then enters it directly (bench/typed/nbody.ts:
    // its two calls per pair of bodies through the VM, 173 ms; compiled, 152).
    let small_typed = (p.sig.as_ref().is_some_and(|s| s.typed()) || news > 0) && ins.len() <= SMALL_TYPED;
    let forced = FORCED.get() == p as *const Proto;
    if std::env::var_os("TSUN_DERE_ALL").is_none() && !small_typed && !forced {
        if typed == 0 {
            return Err("no typed opcode".to_string());
        }
        let share = typed_share();
        if typed * 100 < share * ins.len() {
            return Err(format!("typed opcodes under {share} % ({typed} of {})", ins.len()));
        }
        // A call of a function that stays interpreted is a nested run of the interpreter from
        // compiled code, about 60 instructions more than the interpreter's own call (x64:
        // `helper(v)`, `f64(cx(v))` with `cx = (v) => v.x ?? v[0]`, called from an interpreted
        // loop: 689 instructions an iteration compiled, 629 interpreted), where a typed instruction
        // saves about 8 and a host import's typed call about 190 (a setter with three such calls,
        // four typed instructions and an import's call: 1509 compiled, 1549 interpreted). A
        // function whose typed work, so weighed, is less than what its nested runs cost stays
        // interpreted.
        let nested = interpreted_calls(&ins, p);
        let calli = ins.iter().filter(|i| matches!(i.class, Class::CallI { .. })).count();
        let worth = typed + (CALLI_WORTH - 1) * calli;
        if worth < NESTED_COST * nested {
            return Err(format!("calls of interpreted functions ({nested}) for {typed} typed opcodes ({calli} host calls)"));
        }
    }

    leaders.sort();
    leaders.dedup();
    let index: HashMap<usize, usize> = ins.iter().enumerate().map(|(n, i)| (i.pc, n)).collect();
    // Blocks: a leader, or the instruction after one that ends a block (always a leader when it
    // is reachable, since only jumps reach it).
    let mut starts = Vec::new();
    for (n, i) in ins.iter().enumerate() {
        if leaders.binary_search(&i.pc).is_ok() || (n > 0 && ins[n - 1].ends_block()) {
            starts.push(n);
        }
    }
    for &l in &leaders {
        if !index.contains_key(&l) {
            return Err(format!("jump into the middle of an instruction (pc {l})"));
        }
    }
    let block_at: HashMap<usize, usize> = starts.iter().enumerate().map(|(b, &n)| (ins[n].pc, b)).collect();
    let arrived: Vec<bool> = (0..nregs).map(|r| r <= p.nparams as usize).collect();
    let mut entry = State { rep: vec![Rep::Frame; nregs], init: arrived.clone(), some: arrived };
    // A typed function's typed parameters hold a double or an int32 (its callers are checked:
    // `Proto::sig`): compiled code reads them so at its entry (`codegen`, `run`).
    if let Some(sig) = &p.sig {
        for (j, t) in sig.params.iter().enumerate() {
            if 1 + j < nregs {
                match t {
                    Ty::F64 => entry.rep[1 + j] = Rep::Float,
                    Ty::I32 => entry.rep[1 + j] = Rep::Int,
                    _ => {}
                }
            }
        }
    }
    let live = liveness(p)?;
    let own_ret = !p.rest && p.flags & (tsundere_core::func::GENERATOR | tsundere_core::func::ASYNC) == 0;
    let mut plan = Plan {
        ins,
        starts,
        block_at,
        entry,
        block_in: Vec::new(),
        live,
        intrinsics: HashMap::new(),
        natives: HashMap::new(),
        direct: HashMap::new(),
        invariant: Vec::new(),
        own_ret,
        heap: Regs::default(),
        pooled: HashMap::new(),
        groups: Vec::new(),
    };
    plan.intrinsics = intrinsics(&plan, p);
    plan.natives = natives(&plan, p);
    plan.direct = direct_calls(&plan, p);
    for i in plan.ins.iter_mut() {
        i.call_ret = plan.direct.get(&i.pc).filter(|d| d.callee.is_some() && d.ret != Ty::Dyn).map(|d| d.ret);
    }
    plan.invariant = invariant_receivers(&plan, p);
    (plan.pooled, plan.groups) = fields::field_groups(&plan, p);

    // Forward dataflow to a fixpoint, without checks: reads are verified on the final states.
    let nb = plan.starts.len();
    let mut block_in: Vec<Option<State>> = vec![None; nb];
    block_in[0] = Some(plan.entry.clone());
    let mut queued = vec![false; nb];
    let mut work = vec![0usize];
    queued[0] = true;
    while let Some(bi) = work.pop() {
        queued[bi] = false;
        let mut st = block_in[bi].clone().unwrap();
        let mut jump_st = None;
        for n in plan.range(bi) {
            jump_st = step(&mut st, &plan.ins[n], p, false)?;
        }
        let (fall, jump) = plan.succs(bi);
        let outs = [(fall, &st), (jump, jump_st.as_ref().unwrap_or(&st))];
        for (s, out) in outs {
            let Some(s) = s else { continue };
            let mut new = match &block_in[s] {
                None => out.clone(),
                Some(old) => old.join(out),
            };
            // A register no instruction from here reads before writing it is dead: whatever an
            // edge holds in it, the block starts with the frame's stale value.
            let live = plan.live[&plan.ins[plan.starts[s]].pc];
            for r in 0..nregs {
                if !live.has(r) {
                    new.rep[r] = Rep::Frame;
                    new.init[r] = false;
                    new.some[r] = false;
                }
            }
            if block_in[s].as_ref() != Some(&new) {
                block_in[s] = Some(new);
                if !queued[s] {
                    queued[s] = true;
                    work.push(s);
                }
            }
        }
    }
    // A block no path reaches with a state (behind an exit that the walk above passed): nothing
    // runs it.
    plan.block_in = block_in.into_iter().map(|s| s.unwrap_or_else(|| plan.entry.clone())).collect();
    for bi in 0..nb {
        let mut st = plan.block_in[bi].clone();
        let range = plan.range(bi);
        for n in range.clone() {
            let i = &plan.ins[n];
            step(&mut st, i, p, true).map_err(|e| format!("pc {}: {e}", i.pc))?;
            // The elements a literal takes right after they were read (`[s[0], ..., s[15]]`): every
            // path of the `NewArr` moves them out, so none is left in those registers.
            let next = (n + 1 < range.end).then(|| &plan.ins[n + 1]);
            if i.class == Class::GetElems && next.is_some_and(|j| j.class == Class::NewArr && j.b() == i.a() && j.c() == (i.c() >> 4) + 1) {
                continue;
            }
            heap_regs(&mut plan.heap, i, &st, p);
        }
    }
    // `this` and the parameters, which arrive in the frame; a typed function's typed parameter
    // holds a number (its callers are checked), which needs no release.
    for r in 0..=(p.nparams as usize).min(nregs.saturating_sub(1)) {
        let typed = r > 0 && p.sig.as_ref().is_some_and(|s| s.params.get(r - 1).is_some_and(|t| *t != Ty::Dyn));
        if !typed {
            plan.heap.add(r);
        }
    }
    Ok(plan)
}

/// Adds to `heap` the registers the instruction `i` may leave a heap value in, with `after` the
/// state on its fall-through edge (`Plan::heap`): a register it writes that is the frame's after it
/// (`Loaded`, `Frame`: anything compiled code or the VM wrote through, with its count); a call's
/// result (the callee released the rest of its window), `new`'s object, `NewStruct`'s; what a
/// step writes (everything, for one whose registers are not listed). A literal's values moved
/// out are undefined; a number compiled code stores is none.
fn heap_regs(heap: &mut Regs, i: &Ins, after: &State, p: &Proto) {
    let nregs = after.rep.len();
    match i.class {
        Class::Call | Class::CallI { .. } => heap.add(i.a()),
        Class::New => {
            heap.add(i.a());
            heap.add(i.c());
        }
        Class::NewStruct => heap.add(i.c()),
        Class::NewArr | Class::NewObj => heap.add(i.a()),
        Class::Step => {
            let e = effects(i.w);
            if e.all {
                *heap = Regs::all(nregs);
            } else {
                for &r in &e.writes {
                    heap.add(r);
                }
            }
        }
        _ => {
            let ud = use_def(i.w, p, nregs);
            for r in 0..nregs {
                if (ud.def_fall.has(r) || ud.def_jump.has(r)) && after.rep[r].in_frame() {
                    heap.add(r);
                }
            }
        }
    }
}

/// What an operand read accepts.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Want {
    F,
    W,
    Any,
}

/// The transfer function: updates the state for one instruction to the state on its fall-through
/// edge, and returns the state on its jump edge when that one differs. With `check`, also verifies
/// its reads and constants. Code generation follows it exactly (`codegen` asserts that it
/// does).
pub fn step(st: &mut State, i: &Ins, p: &Proto, check: bool) -> Result<Option<State>, String> {
    let nregs = st.rep.len();
    let reg = |r: usize| if r < nregs { Ok(r) } else { Err(format!("r{r} out of the frame ({nregs} registers)")) };
    let read = |st: &mut State, r: usize, want: Want| -> Result<Rep, String> {
        let r = reg(r)?;
        let rep = st.rep[r];
        if check && want != Want::Any {
            if !st.init[r] {
                return Err(format!("r{r} is read but not written on every path"));
            }
            if matches!((rep, want), (Rep::Int, Want::F) | (Rep::Float, Want::W)) {
                return Err(format!("r{r} is {rep:?} where the opcode wants {want:?}"));
            }
        }
        if rep == Rep::Frame && want != Want::Any {
            st.rep[r] = Rep::Loaded;
        }
        Ok(st.rep[r])
    };
    // A boxed read: a `Frame` register is loaded.
    let load = |st: &mut State, r: usize| -> Result<Rep, String> {
        let r = reg(r)?;
        if st.rep[r] == Rep::Frame {
            st.rep[r] = Rep::Loaded;
        }
        Ok(st.rep[r])
    };
    let write = |st: &mut State, r: usize, rep: Rep| -> Result<(), String> {
        let r = reg(r)?;
        st.rep[r] = rep;
        st.init[r] = true;
        st.some[r] = true;
        Ok(())
    };
    let konst = |n: usize, want: Want| -> Result<Value, String> {
        let v = *p.k.get(n).ok_or_else(|| format!("k{n} out of the constant table"))?;
        if check {
            let ok = match want {
                Want::F => v.is_double(),
                Want::W => v.is_int(),
                Want::Any => v.to_f64().is_some(),
            };
            if !ok {
                return Err(format!("k{n} = {v:?} is not a {want:?} constant"));
            }
        }
        Ok(v)
    };
    // The miss edge of a guarded read: R[A] as it was, stored (`Frame`).
    let missed = |st: &State, a: usize| -> Result<State, String> {
        let mut m = st.clone();
        m.rep[reg(a)?] = Rep::Frame;
        Ok(m)
    };
    // The registers the VM wrote are the frame's. An instruction that may write any register may
    // have written each (`some`), and writes its A when A is a register.
    let vm_wrote = |st: &mut State, e: &Effects| -> Result<(), String> {
        if e.all {
            for r in 0..nregs {
                st.rep[r] = Rep::Frame;
                st.some[r] = true;
            }
            if let opcode::Layout::Abc(opcode::Field::Reg, ..) | opcode::Layout::Abx(opcode::Field::Reg, _) = opcode::form(i.op()).layout {
                st.init[reg(i.a())?] = true;
            }
        } else {
            for &r in &e.writes {
                write(st, r, Rep::Frame)?;
            }
        }
        Ok(())
    };
    match i.class {
        Class::F(_, rhs) => {
            read(st, i.b(), Want::F)?;
            match rhs {
                Rhs::Reg => drop(read(st, i.c(), Want::F)?),
                _ => drop(konst(i.c(), Want::F)?),
            }
            write(st, i.a(), Rep::Float)?;
        }
        Class::W(op, rhs) => {
            read(st, i.b(), Want::W)?;
            if rhs == Rhs::Reg {
                read(st, i.c(), Want::W)?;
            }
            let rep = if matches!(op, WOp::Div | WOp::UShr) { Rep::Float } else { Rep::Int };
            write(st, i.a(), rep)?;
        }
        Class::JF(j) | Class::JW(j) => {
            let want = if matches!(i.class, Class::JF(_)) { Want::F } else { Want::W };
            read(st, i.a(), want)?;
            if j.k {
                konst(i.b(), want)?;
            } else {
                read(st, i.b(), want)?;
            }
        }
        Class::WToF => {
            read(st, i.b(), Want::W)?;
            write(st, i.a(), Rep::Float)?;
        }
        Class::ToF64 => {
            load(st, i.b())?;
            write(st, i.a(), Rep::Float)?;
        }
        Class::ToI32 => {
            load(st, i.b())?;
            write(st, i.a(), Rep::Int)?;
        }
        Class::Move => {
            let rep = match load(st, i.b())? {
                r @ (Rep::Int | Rep::Float | Rep::Boxed) => r,
                // A value that may be a heap value is written through.
                _ => Rep::Loaded,
            };
            write(st, i.a(), rep)?;
        }
        Class::LoadI => write(st, i.a(), Rep::Int)?,
        Class::LoadK => {
            let v = konst(opcode::bx(i.w), Want::Any)?;
            write(st, i.a(), if v.is_int() { Rep::Int } else { Rep::Float })?;
        }
        Class::LoadPrim => write(st, i.a(), Rep::Boxed)?,
        Class::LoadKRef | Class::GetMod | Class::GetUp | Class::GetGlobal => write(st, i.a(), Rep::Loaded)?,
        Class::GetCell => {
            load(st, i.b())?;
            write(st, i.a(), Rep::Loaded)?;
        }
        Class::SetMod | Class::SetUp => drop(load(st, i.a())?),
        Class::SetCell => {
            load(st, i.a())?;
            load(st, i.b())?;
        }
        Class::Truthy { .. } | Class::Nil { .. } | Class::TypeIs { .. } => drop(load(st, i.a())?),
        Class::Eq { k, .. } => {
            load(st, i.a())?;
            if !k {
                load(st, i.b())?;
            } else if i.b() >= p.k.len() {
                return Err(format!("k{} out of the constant table", i.b()));
            }
        }
        Class::NewEnd => {
            load(st, i.a())?;
            write(st, i.a(), Rep::Frame)?;
            write(st, i.c(), Rep::Frame)?;
        }
        Class::GetProp => {
            load(st, i.b())?;
            write(st, i.a(), Rep::Loaded)?;
        }
        Class::GetElem { imm } => {
            load(st, i.b())?;
            if !imm {
                load(st, i.c())?;
            }
            write(st, i.a(), Rep::Loaded)?;
        }
        Class::SetProp => {
            load(st, i.a())?;
            load(st, i.b())?;
        }
        Class::SetElem => {
            load(st, i.a())?;
            load(st, i.b())?;
            load(st, i.c())?;
        }
        Class::GetField(kind) => {
            load(st, i.b())?;
            let miss = missed(st, i.a())?;
            write(st, i.a(), kind.rep())?;
            return Ok(Some(miss));
        }
        Class::GetDense(kind) | Class::GetTyped(kind) => {
            load(st, i.b())?;
            load(st, i.c())?;
            let miss = missed(st, i.a())?;
            write(st, i.a(), kind.rep())?;
            return Ok(Some(miss));
        }
        Class::LenW => {
            load(st, i.b())?;
            let miss = missed(st, i.a())?;
            write(st, i.a(), Rep::Int)?;
            return Ok(Some(miss));
        }
        Class::SetField(kind) => {
            load(st, i.a())?;
            read(st, i.b(), if kind == Kind::F { Want::F } else { Want::W })?;
        }
        Class::SetDense(kind) | Class::SetTyped(kind) => {
            load(st, i.a())?;
            load(st, i.b())?;
            read(st, i.c(), if kind == Kind::F { Want::F } else { Want::W })?;
        }
        Class::SetNum { int } => {
            load(st, i.a())?;
            load(st, i.b())?;
            read(st, i.c(), if int { Want::W } else { Want::F })?;
        }
        Class::GetFieldNum { .. } | Class::GetPropNum => {
            load(st, i.b())?;
            write(st, i.a(), Rep::Float)?;
        }
        // The value is written through, with its count (a heap value is never only in a
        // variable); a lead whose proof fails leaves before it, with the state as it was.
        Class::GetFieldD => {
            load(st, i.b())?;
            write(st, i.a(), Rep::Loaded)?;
        }
        Class::SetFieldD => {
            load(st, i.a())?;
            load(st, i.b())?;
        }
        Class::GetNum { int, imm } => {
            load(st, i.b())?;
            if !imm {
                load(st, i.c())?;
            }
            write(st, i.a(), if int { Rep::Int } else { Rep::Float })?;
        }
        Class::GetNums => {
            load(st, i.b())?;
            for r in i.a()..i.a() + (i.c() >> 4) + 1 {
                write(st, r, Rep::Float)?;
            }
        }
        Class::GetElems => {
            load(st, i.b())?;
            for r in i.a()..i.a() + (i.c() >> 4) + 1 {
                write(st, r, Rep::Loaded)?;
            }
        }
        Class::Arith(_, rhs) => {
            let x = load(st, i.b())?;
            let y = if rhs == Rhs::Reg { load(st, i.c())? } else { Rep::Int };
            // Of numbers and primitives, a number; anything else may give a string (a sum) or a
            // BigInt, which are the frame's. A constant operand is a number (`classify`).
            let num = |r: Rep| matches!(r, Rep::Int | Rep::Float | Rep::Boxed);
            write(st, i.a(), if num(x) && num(y) { Rep::Boxed } else { Rep::Loaded })?;
        }
        Class::Neg => {
            // `-x` of a BigInt is one.
            let x = load(st, i.b())?;
            write(st, i.a(), if matches!(x, Rep::Int | Rep::Float | Rep::Boxed) { Rep::Boxed } else { Rep::Loaded })?;
        }
        Class::NewArr | Class::NewObj => {
            // The values move into the array: R[B..] are undefined after it.
            for r in i.b()..i.b() + i.c() {
                let r = reg(r)?;
                let rep = if st.rep[r].in_frame() { Rep::Frame } else { Rep::Boxed };
                write(st, r, rep)?;
            }
            write(st, i.a(), Rep::Loaded)?;
        }
        Class::ToDense => drop(load(st, i.a())?),
        Class::NewArrK => write(st, i.a(), Rep::Loaded)?,
        Class::NewTarget => write(st, i.a(), Rep::Frame)?,
        Class::TypeOf => {
            load(st, i.b())?;
            write(st, i.a(), Rep::Loaded)?;
        }
        Class::LooseEq { .. } => {
            load(st, i.a())?;
            load(st, i.b())?;
        }
        Class::Cmp(j) => {
            load(st, i.a())?;
            if !j.k {
                load(st, i.b())?;
            }
        }
        Class::NewStruct => {
            // The callee and the arguments are read; on the miss nothing changed. Made, R[C] holds
            // the instance and the window is spent, as after a call: what a field took moved out
            // of the frame, and nothing above R[A] is read before it is written again.
            let a = reg(i.a())?;
            reg(a + 3 + i.b().saturating_sub(1))?;
            let c = reg(i.c())?;
            load(st, a)?;
            for r in a + 4..a + 4 + i.b() {
                load(st, r)?;
            }
            let miss = st.clone();
            for r in a + 1..nregs {
                st.rep[r] = Rep::Frame;
                st.init[r] = false;
                st.some[r] = false;
            }
            write(st, c, Rep::Loaded)?;
            return Ok(Some(miss));
        }
        Class::CallI { n, rep } => {
            // The arguments, each as the verifier proved it (a double, an int32, a value).
            let a = reg(i.a())?;
            reg(a + 3 + n as usize)?;
            for r in a + 4..a + 4 + n as usize {
                read(st, r, Want::Any)?;
            }
            // Everything above R[A] is dead after it, as after a call.
            for r in a + 1..nregs {
                st.rep[r] = Rep::Frame;
                st.init[r] = false;
                st.some[r] = false;
            }
            let rep = match rep {
                1 => Rep::Float,
                2 => Rep::Int,
                _ => Rep::Frame,
            };
            write(st, a, rep)?;
        }
        Class::Call | Class::New => {
            // The window: the callee, the links, `this`, the arguments.
            let a = reg(i.a())?;
            reg(a + 3 + call_args(i.w, p).saturating_sub(1))?;
            // Everything above the callee slot is dead after a call (the compiler's rule):
            // a JS callee released its window.
            for r in a + 1..nregs {
                st.rep[r] = Rep::Frame;
                st.init[r] = false;
                st.some[r] = false;
            }
            // A typed function's result (`Ins::call_ret`) is held as its type.
            let rep = match i.call_ret {
                Some(Ty::F64) => Rep::Float,
                Some(Ty::I32) => Rep::Int,
                _ => Rep::Frame,
            };
            write(st, a, rep)?;
            if i.class == Class::New {
                write(st, reg(i.c())?, Rep::Frame)?;
            }
        }
        Class::Step => {
            let e = effects(i.w);
            for &r in e.reads.iter().chain(&e.writes) {
                reg(r)?;
            }
            vm_wrote(st, &e)?;
        }
        Class::Ret => {
            // The result is stored at the exit if compiled code holds it; nothing is loaded.
            let r = reg(i.a())?;
            if check && !st.init[r] {
                return Err(format!("r{r} is returned but not written on every path"));
            }
        }
        Class::Jmp | Class::RetUndef | Class::Exit => {}
        // The callee the call read is tested: both edges have the state as it was.
        Class::GuardFn => drop(load(st, i.a())?),
        // The jump's edge, which compiled code does not take: R[A] the frame's.
        // The jump's edge has the unit in R[A]; the other the call as written.
        Class::StrCode => {
            load(st, i.a() + 3)?;
            load(st, i.a() + 4)?;
            let mut hit = st.clone();
            write(&mut hit, i.a(), Rep::Int)?;
            return Ok(Some(hit));
        }
        Class::MathF => {
            for r in i.a() + 4..i.a() + 4 + i.b() {
                load(st, r)?;
            }
            let mut hit = st.clone();
            write(&mut hit, i.a(), Rep::Frame)?;
            return Ok(Some(hit));
        }
    }
    Ok(None)
}

// -------------------------------------------------------------------------------------------------
// Liveness













/// The share of a function's instructions, in percent, that must be typed for it to be compiled
/// (10; `TSUN_DERE_SHARE=n` sets it, for a measurement): an untyped instruction is hundreds of
/// bytes of machine code (docs/jit.md, "Code size"), so a function that is mostly untyped costs
/// more compiled than it gains. Read once.
fn typed_share() -> usize {
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| std::env::var("TSUN_DERE_SHARE").ok().and_then(|v| v.parse().ok()).unwrap_or(10))
}
