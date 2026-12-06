//! What compiled code executes of a function, and the representation of every register at each
//! block's entry.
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
/// VM (codegen.rs, `call_up`): `Call` / `CallM` / `CallT` with no `Math` function or typed array's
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
    /// test (codegen.rs, `call_up`).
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
    /// `CallI`: a host function the module imports, called with its `n` arguments in their
    /// representations, its result in `rep`'s (`imports::Rep`'s number): the function's fast entry
    /// from compiled code (codegen.rs, `call_import`).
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
                | Class::SetNum { .. }
                | Class::CallI { .. }
        )
    }
}

/// The class of the instruction `w`. Matched by name: opcode numbers may change.
fn classify(w: u32, p: &Proto) -> Class {
    use Class::*;
    let j = |cc, k, swap, neg| Jcc { cc, k, swap, neg };
    match opcode::op_of(w) {
        Op::AddF => F(FOp::Add, Rhs::Reg),
        Op::AddKF => F(FOp::Add, Rhs::K),
        Op::SubF => F(FOp::Sub, Rhs::Reg),
        Op::SubKF => F(FOp::Sub, Rhs::K),
        Op::MulF => F(FOp::Mul, Rhs::Reg),
        Op::MulKF => F(FOp::Mul, Rhs::K),
        Op::DivF => F(FOp::Div, Rhs::Reg),
        Op::DivKF => F(FOp::Div, Rhs::K),
        Op::ModF => F(FOp::Mod, Rhs::Reg),
        Op::ModKF => F(FOp::Mod, Rhs::K),
        Op::AddIW => W(WOp::AddChecked, Rhs::Imm),
        Op::SubIW => W(WOp::SubChecked, Rhs::Imm),
        Op::AddWrap => W(WOp::AddWrap, Rhs::Reg),
        Op::SubWrap => W(WOp::SubWrap, Rhs::Reg),
        Op::MulWrap => W(WOp::MulWrap, Rhs::Reg),
        Op::DivW => W(WOp::Div, Rhs::Reg),
        Op::UShrW => W(WOp::UShr, Rhs::Reg),
        Op::BitAndW => W(WOp::And, Rhs::Reg),
        Op::BitOrW => W(WOp::Or, Rhs::Reg),
        Op::BitXorW => W(WOp::Xor, Rhs::Reg),
        Op::ShlW => W(WOp::Shl, Rhs::Reg),
        Op::ShrW => W(WOp::Shr, Rhs::Reg),
        Op::WToF => WToF,
        Op::ToF64 => ToF64,
        Op::ToI32 => ToI32,
        // `JN..` is the negation (a NaN operand takes the jump); `JGtK x k` is `k < x`.
        Op::JLtF => JF(j(Cc::Lt, false, false, false)),
        Op::JLeF => JF(j(Cc::Le, false, false, false)),
        Op::JNLtF => JF(j(Cc::Lt, false, false, true)),
        Op::JNLeF => JF(j(Cc::Le, false, false, true)),
        Op::JEqF => JF(j(Cc::Eq, false, false, false)),
        Op::JNeF => JF(j(Cc::Eq, false, false, true)),
        Op::JLtKF => JF(j(Cc::Lt, true, false, false)),
        Op::JLeKF => JF(j(Cc::Le, true, false, false)),
        Op::JGtKF => JF(j(Cc::Lt, true, true, false)),
        Op::JGeKF => JF(j(Cc::Le, true, true, false)),
        Op::JNLtKF => JF(j(Cc::Lt, true, false, true)),
        Op::JNLeKF => JF(j(Cc::Le, true, false, true)),
        Op::JNGtKF => JF(j(Cc::Lt, true, true, true)),
        Op::JNGeKF => JF(j(Cc::Le, true, true, true)),
        Op::JEqKF => JF(j(Cc::Eq, true, false, false)),
        Op::JNeKF => JF(j(Cc::Eq, true, false, true)),
        Op::JLtW => JW(j(Cc::Lt, false, false, false)),
        Op::JLeW => JW(j(Cc::Le, false, false, false)),
        Op::JNLtW => JW(j(Cc::Lt, false, false, true)),
        Op::JNLeW => JW(j(Cc::Le, false, false, true)),
        Op::JEqW => JW(j(Cc::Eq, false, false, false)),
        Op::JNeW => JW(j(Cc::Eq, false, false, true)),
        Op::JLtKW => JW(j(Cc::Lt, true, false, false)),
        Op::JLeKW => JW(j(Cc::Le, true, false, false)),
        Op::JGtKW => JW(j(Cc::Lt, true, true, false)),
        Op::JGeKW => JW(j(Cc::Le, true, true, false)),
        Op::JNLtKW => JW(j(Cc::Lt, true, false, true)),
        Op::JNLeKW => JW(j(Cc::Le, true, false, true)),
        Op::JNGtKW => JW(j(Cc::Lt, true, true, true)),
        Op::JNGeKW => JW(j(Cc::Le, true, true, true)),
        Op::JEqKW => JW(j(Cc::Eq, true, false, false)),
        Op::JNeKW => JW(j(Cc::Eq, true, false, true)),
        Op::Jmp => Jmp,
        Op::Move => Move,
        Op::LoadI => LoadI,
        Op::LoadK => match p.k.get(opcode::bx(w)) {
            Some(v) if v.to_f64().is_some() => LoadK,
            Some(_) => LoadKRef,
            None => Exit,
        },
        Op::LoadPrim => LoadPrim,
        Op::Ret => Ret,
        Op::RetUndef => RetUndef,
        Op::GetMod => GetMod,
        Op::SetMod => SetMod,
        Op::GetUp => GetUp,
        Op::SetUp => SetUp,
        Op::GetCell => GetCell,
        Op::SetCell => SetCell,
        Op::JmpIf => Truthy { neg: false },
        Op::JmpIfNot => Truthy { neg: true },
        Op::JmpNil => Nil { neg: false },
        Op::JmpNotNil => Nil { neg: true },
        Op::JTypeOf => TypeIs { neg: false },
        Op::JNTypeOf => TypeIs { neg: true },
        Op::JEq => Eq { k: false, neg: false },
        Op::JNe => Eq { k: false, neg: true },
        Op::JEqK => Eq { k: true, neg: false },
        Op::JNeK => Eq { k: true, neg: true },
        Op::NewEnd => NewEnd,
        // A site rewrites itself within its family (`props.rs`): the class is the family's.
        Op::GetProp | Op::GetPropOwn | Op::GetPropProto | Op::GetPropExtra | Op::GetArrLen | Op::GetPropGetter | Op::GetPropPoly => GetProp,
        Op::SetProp | Op::SetPropOwn | Op::SetPropExtra | Op::SetPropAdd | Op::SetPropSetter | Op::SetPropPoly | Op::SetPropNum => SetProp,
        Op::GetFieldF => GetField(Kind::F),
        Op::GetFieldW => GetField(Kind::W),
        Op::GetFieldV => GetField(Kind::V),
        Op::SetFieldF => SetField(Kind::F),
        Op::SetFieldW => SetField(Kind::W),
        Op::GetElemF => GetDense(Kind::F),
        Op::GetElemW => GetDense(Kind::W),
        Op::GetElemV => GetDense(Kind::V),
        Op::SetElemF => SetDense(Kind::F),
        Op::SetElemW => SetDense(Kind::W),
        Op::GetTypedF => GetTyped(Kind::F),
        Op::GetTypedW => GetTyped(Kind::W),
        Op::SetTypedF => SetTyped(Kind::F),
        Op::SetTypedW => SetTyped(Kind::W),
        Op::GetLenW => LenW,
        Op::GetFieldNF => GetFieldNum { int: false },
        Op::GetFieldNW => GetFieldNum { int: true },
        Op::GetNumF => GetNum { int: false, imm: false },
        Op::GetNumFI => GetNum { int: false, imm: true },
        Op::GetNumW => GetNum { int: true, imm: false },
        Op::GetNumWI => GetNum { int: true, imm: true },
        Op::GetNumsF => GetNums,
        Op::GetElems => GetElems,
        Op::SetNumF => SetNum { int: false },
        Op::SetNumW => SetNum { int: true },
        Op::GetElem => GetElem { imm: false },
        Op::GetElemI => GetElem { imm: true },
        Op::SetElem => SetElem,
        Op::Add => Arith(AOp::Add, Rhs::Reg),
        Op::AddK if p.k.get(opcode::c(w)).is_some_and(|v| v.to_f64().is_some()) => Arith(AOp::Add, Rhs::K),
        Op::AddI => Arith(AOp::Add, Rhs::Imm),
        Op::Sub => Arith(AOp::Sub, Rhs::Reg),
        Op::SubK if p.k.get(opcode::c(w)).is_some_and(|v| v.to_f64().is_some()) => Arith(AOp::Sub, Rhs::K),
        Op::SubI => Arith(AOp::Sub, Rhs::Imm),
        // `++` / `--`: `SubI` on numbers; a string or a BigInt is the handler's.
        Op::Incr => Arith(AOp::Sub, Rhs::Imm),
        Op::Mul => Arith(AOp::Mul, Rhs::Reg),
        Op::MulK if p.k.get(opcode::c(w)).is_some_and(|v| v.to_f64().is_some()) => Arith(AOp::Mul, Rhs::K),
        Op::Div => Arith(AOp::Div, Rhs::Reg),
        Op::DivK if p.k.get(opcode::c(w)).is_some_and(|v| v.to_f64().is_some()) => Arith(AOp::Div, Rhs::K),
        Op::NewArr => NewArr,
        Op::NewObj => NewObj,
        Op::NewArrK => NewArrK,
        Op::NewTarget => NewTarget,
        Op::TypeOf => TypeOf,
        Op::GetGlobal => GetGlobal,
        Op::JLooseEq => LooseEq { neg: false },
        Op::JLooseNe => LooseEq { neg: true },
        Op::ToDense => ToDense,
        Op::Neg => Neg,
        Op::JLt => Cmp(j(Cc::Lt, false, false, false)),
        Op::JLe => Cmp(j(Cc::Le, false, false, false)),
        Op::JNLt => Cmp(j(Cc::Lt, false, false, true)),
        Op::JNLe => Cmp(j(Cc::Le, false, false, true)),
        Op::JLtK if p.k.get(opcode::b(w)).is_some_and(|v| v.to_f64().is_some()) => Cmp(j(Cc::Lt, true, false, false)),
        Op::JLeK if p.k.get(opcode::b(w)).is_some_and(|v| v.to_f64().is_some()) => Cmp(j(Cc::Le, true, false, false)),
        Op::JGtK if p.k.get(opcode::b(w)).is_some_and(|v| v.to_f64().is_some()) => Cmp(j(Cc::Lt, true, true, false)),
        Op::JGeK if p.k.get(opcode::b(w)).is_some_and(|v| v.to_f64().is_some()) => Cmp(j(Cc::Le, true, true, false)),
        Op::JNLtK if p.k.get(opcode::b(w)).is_some_and(|v| v.to_f64().is_some()) => Cmp(j(Cc::Lt, true, false, true)),
        Op::JNLeK if p.k.get(opcode::b(w)).is_some_and(|v| v.to_f64().is_some()) => Cmp(j(Cc::Le, true, false, true)),
        Op::JNGtK if p.k.get(opcode::b(w)).is_some_and(|v| v.to_f64().is_some()) => Cmp(j(Cc::Lt, true, true, true)),
        Op::JNGeK if p.k.get(opcode::b(w)).is_some_and(|v| v.to_f64().is_some()) => Cmp(j(Cc::Le, true, true, true)),
        Op::Call | Op::CallM | Op::CallT => Call,
        Op::New | Op::NewSelf => New,
        Op::NewStruct => NewStruct,
        // An import whose signature is a typed call's, which the verifier holds the call to.
        Op::CallI => match p.import_of(opcode::bx(w)).and_then(|f| f.sig.as_ref()).and_then(|s| s.typed()) {
            Some((args, rep)) => CallI { n: args.len() as u8, rep: rep as u8 },
            None => Exit,
        },
        op if steppable(op) => Step,
        _ => Exit,
    }
}

/// The registers an instruction run by the VM (a step, a slow path, a call) reads and writes:
/// what compiled code stores before it and treats as the frame's after it. `all`: any register.
pub struct Effects {
    pub reads: Vec<usize>,
    pub writes: Vec<usize>,
    pub all: bool,
}

/// The effects of the instruction `w`, from its opcode (`verify/flow/values.rs` and
/// `verify/flow/rules.rs` have the same rules). An opcode not listed may read and write anything.
pub fn effects(w: u32) -> Effects {
    use Op::*;
    let (a, b, c) = (opcode::a(w), opcode::b(w), opcode::c(w));
    let e = |reads: &[usize], writes: &[usize]| Effects { reads: reads.to_vec(), writes: writes.to_vec(), all: false };
    let range = |from: usize, n: usize| (from..from + n).collect::<Vec<_>>();
    match opcode::op_of(w) {
        Add | Sub | Mul | Div | Mod | Pow | BitAnd | BitOr | BitXor | Shl | Shr | UShr | InstanceOf | In | GetElem | DelElem
        | GetElemF | GetElemW | GetElemV | GetTypedF | GetTypedW | GetNumF | GetNumW => e(&[b, c], &[a]),
        GetNumsF | GetElems => e(&[b], &range(a, (c >> 4) + 1)),
        Neg | AddK | SubK | MulK | DivK | ModK | AddI | SubI | Incr | ToNum | ToNumeric | BitNot | TypeOf | ToStr | ToKey | GetElemI | DelProp
        | GetFieldF | GetFieldW | GetFieldV | GetLenW | GetNumFI | GetNumWI | GetCell | ToF64 | ToI32 | GetFieldNF | GetFieldNW => e(&[b], &[a]),
        JLt | JLe | JNLt | JNLe | JEq | JNe | JLooseEq | JLooseNe | SetElemF | SetElemW | SetFieldF | SetFieldW | ArrPush | ArrSpread
        | DefProp | CopyProps | SetCell => e(&[a, b], &[]),
        SetElem | SetTypedF | SetTypedW | SetNumF | SetNumW => e(&[a, b, c], &[]),
        JLtK | JLeK | JGtK | JGeK | JNLtK | JNLeK | JNGtK | JNGeK | JEqK | JNeK | JmpIf | JmpIfNot | JmpNil | JmpNotNil | ReqObj
        | ToDense | SetUp | SetMod | JTypeOf | JNTypeOf => e(&[a], &[]),
        NewArrK | GetGlobal | NewCell | GetUp | GetMod | LoadPrim | LoadI | LoadK | NewTarget | LoadCallee => e(&[], &[a]),
        // The cells it captures are heap values, which the frame holds.
        Closure => e(&[], &[a]),
        StrCat => e(&range(b, c), &[a]),
        NewObj | NewArr => {
            let mut writes = range(b, c);
            writes.push(a);
            e(&range(b, c), &writes)
        }
        ObjRest => e(&range(b, 1 + c), &[a]),
        NewEnd => e(&[a, c], &[a, c]),
        Move => e(&[b], &[a]),
        _ => Effects { reads: vec![], writes: vec![], all: true },
    }
}

/// The name of the opcode of `w`.
pub fn op_name(w: u32) -> &'static str {
    OP_NAMES[opcode::op_of(w) as usize]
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

/// The arguments of the call `w` (`Call`, `CallM`, `CallT`, `New`, `NewSelf`): B, or the
/// parameters of the typed function `CallT` calls.
pub fn call_args(w: u32, p: &Proto) -> usize {
    if opcode::op_of(w) == Op::CallT {
        // SAFETY: a function of the module, which lives as long as `p`.
        tsundere_core::interp::jit::slot_function(p, opcode::bx(w)).map_or(0, |f| unsafe { (*f).nparams as usize })
    } else if let Class::CallI { n, .. } = classify(w, p) {
        n as usize
    } else {
        opcode::b(w)
    }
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

/// The jump target of the instruction at `pc`, if it has one: the offset in its AUX word (a
/// conditional jump's, a guarded element access's miss) or its last word (a field's miss), from
/// the next instruction; `Jmp`'s in the word itself.
fn jump_target(code: &[u32], pc: usize, op: Op) -> Result<Option<usize>, String> {
    let next = pc + opcode::len(op);
    let word = |at: usize| code.get(at).copied().ok_or_else(|| format!("truncated instruction at pc {pc}"));
    let to = |off: isize| -> Result<Option<usize>, String> {
        let t = next as isize + off;
        if t < 0 { Err(format!("pc {pc} jumps before the code")) } else { Ok(Some(t as usize)) }
    };
    if op == Op::Jmp {
        return to(opcode::sj(code[pc]));
    }
    match opcode::form(op).aux {
        Aux::Jump => to(word(pc + 1)? as i32 as isize),
        Aux::Field | Aux::Struct => to(word(next - 1)? as i32 as isize),
        _ => Ok(None),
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

/// The typed instructions of the function, reachable or not.
pub fn typed_in(p: &Proto) -> usize {
    let mut n = 0;
    let mut pc = 0;
    while pc < p.code.len() {
        let w = opcode::generic(p.code[pc]);
        n += classify(w, p).typed() as usize;
        pc += opcode::len(opcode::op_of(w));
    }
    n
}

/// Whether `analyze` may compile `p`, by a look at its instructions that makes no plan: an
/// instruction that counts as typed there, a struct class's constructor, a typed function. Only a
/// function of none of these is refused for sure ("no typed opcode"), and never waited for.
pub fn may_compile(p: &Proto) -> bool {
    if !p.struct_fields.is_empty() || p.sig.as_ref().is_some_and(|s| s.typed()) {
        return true;
    }
    let mut pc = 0;
    while pc < p.code.len() {
        let w = opcode::generic(p.code[pc]);
        let op = opcode::op_of(w);
        if classify(w, p).typed() || matches!(op, Op::NewStruct | Op::GetElems) {
            return true;
        }
        pc += opcode::len(op);
    }
    false
}

/// Whether some instruction of `p` jumps back to itself or before it: a loop, which compiled code
/// can only run when it is entered at the function's start (there is no entry into compiled code
/// in the middle of a function).
pub fn has_loop(p: &Proto) -> bool {
    let mut pc = 0;
    while pc < p.code.len() {
        let w = opcode::generic(p.code[pc]);
        let op = opcode::op_of(w);
        if let Ok(Some(t)) = jump_target(&p.code, pc, op)
            && t <= pc
        {
            return true;
        }
        pc += opcode::len(op);
    }
    false
}

/// What compiled code saves of the interpreter's instructions, in typed instructions' worth (about
/// 8 instructions each, x64): a host import's typed call (`CallI`, about 190: 246 interpreted, 55
/// by its raw entry), and what a call of a function that stays interpreted costs it (a nested run
/// of the interpreter, about 60 more than the interpreter's call): `analyze`, `interpreted_calls`.
const CALLI_WORTH: usize = 24;
const NESTED_COST: usize = 8;

/// The calls among `ins` (in pc order) that will run the interpreter nested: a `Call` whose callee
/// the instructions before it in its block read from a module slot that holds, when the function
/// is compiled, a closure of a function the JIT does not compile (`may_compile` false, or refused
/// already). Only the calls before the function's first branch, which every call of it makes: one
/// on a path of a branch may be the path a program never takes (a setter's `typeof v ===
/// "number"` with the helpers' calls in its other branch). None in a function with a loop: a loop
/// compiled saves more of the interpreter's work than its typed instructions say (its moves,
/// reads and jumps inline), and it ran faster compiled with a call of an interpreted function in
/// it (an empty one: 287 instructions an iteration, 324 interpreted). Only a hint for the
/// planner, as `natives` is: the slot may hold another later.
fn interpreted_calls(ins: &[Ins], p: &Proto) -> usize {
    let nregs = p.nregs as usize;
    if ins.iter().any(|i| i.target.is_some_and(|t| t <= i.pc)) {
        return 0;
    }
    let branch = |i: &Ins| {
        matches!(
            i.class,
            Class::Jmp | Class::JF(_) | Class::JW(_) | Class::Truthy { .. } | Class::Nil { .. } | Class::TypeIs { .. } | Class::Eq { .. } | Class::Cmp(_) | Class::LooseEq { .. }
        ) || (i.class == Class::Step && i.target.is_some())
    };
    let first_branch = ins.iter().position(branch).unwrap_or(ins.len());
    let mut n = 0;
    for (k, i) in ins.iter().enumerate() {
        if i.op() != Op::Call || k >= first_branch {
            continue;
        }
        let a = i.a();
        let Some(def) = ins[..k].iter().rev().take_while(|j| !j.ends_block()).find(|j| use_def(j.w, p, nregs).def_fall.has(a)) else { continue };
        if def.class != Class::GetMod || def.a() != a {
            continue;
        }
        // SAFETY: the slot's value is alive while the module is; a closure's function is.
        let Some(f) = (unsafe { tsundere_core::interp::jit::closure_function(tsundere_core::interp::jit::module_slot_value(p, opcode::bx(def.w))) }) else { continue };
        let f = unsafe { &*f };
        let refused = matches!(tsundere_core::interp::jit::compiled(f), (true, None));
        // A small one is compiled for its callers once this one calls it (`compile_callee`).
        let later = tsundere_core::interp::jit::callee_direct(f) && small_callee(f);
        if (refused || !may_compile(f)) && !later {
            n += 1;
        }
    }
    n
}

/// The most instructions of a function compiled for its compiled callers whatever they are
/// (`compile_callee`): an untyped helper (`(v) => v.x ?? v[0]`), which a compiled caller then enters
/// directly, where its call of an interpreted function is a nested run of the interpreter.
pub const SMALL_CALLEE: usize = 32;

thread_local! {
    /// The function `compile_callee` compiles now: `analyze` takes it whatever its typed share.
    pub static FORCED: std::cell::Cell<*const Proto> = const { std::cell::Cell::new(std::ptr::null()) };
}

/// Whether `p` has at most `SMALL_CALLEE` instructions.
pub fn small_callee(p: &Proto) -> bool {
    let (mut n, mut pc) = (0, 0);
    while pc < p.code.len() {
        n += 1;
        if n > SMALL_CALLEE {
            return false;
        }
        pc += opcode::len(opcode::op_of(opcode::generic(p.code[pc])));
    }
    true
}

/// The most instructions a typed function compiled whatever its typed share has (`analyze`).
const SMALL_TYPED: usize = 24;

pub fn analyze(p: &Proto) -> Result<Plan, String> {
    let code = &p.code;
    let nregs = p.nregs as usize;
    // Reachable instructions, from pc 0.
    let mut found: HashMap<usize, Ins> = HashMap::new();
    let mut leaders = vec![0usize];
    let mut work = vec![0usize];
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
            work.push(t);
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
    let mut ins: Vec<Ins> = found.into_values().collect();
    ins.sort_by_key(|i| i.pc);
    // What is worth compiling: typed code, a tenth of what compiled code would run at least. Code
    // without types runs about as fast compiled as interpreted (its instructions are calls into
    // the VM, or inline paths that do what the handlers do), and costs compile time and memory
    // (`TSUN_DERE_ALL=1` compiles every function: what the `jit-all` executors test).
    // A struct class's constructor counts its stores (`this.x = ...`: the struct's converting
    // writes, `SetPropNum`, inline in compiled code) as typed; and it is compiled whatever the
    // count (below): `Mat4`'s, which copies its source, took 13 ns more compiled when its calls
    // and returns went through the VM, and 7 ns less since they are made in compiled code.
    let stores = if p.struct_fields.is_empty() { 0 } else { ins.iter().filter(|i| i.class == Class::SetProp).count() };
    // A `NewStruct` counts too: compiled code makes the struct inline, where the interpreter
    // dispatches its handler (its miss's `new` as written is code no hit path runs).
    let news = ins.iter().filter(|i| i.class == Class::NewStruct).count();
    // A `GetNumsF` or a `GetElems` is the reads it stands for.
    let runs: usize = ins.iter().filter(|i| matches!(i.class, Class::GetNums | Class::GetElems)).map(|i| i.c() >> 4).sum();
    let typed = ins.iter().filter(|i| i.class.typed()).count() + stores + news + runs;
    // A struct class's constructor is compiled whatever it does: its paths are short and every
    // `new` of the class that is no `NewStruct` runs one (`new Mat4(buf)`'s copy, `new Vec3(v)`).
    // So is a small typed function (`Proto::sig`): its callers are typed code, which calls it
    // directly when both are compiled (codegen.rs, "Direct calls"), where a call into an
    // interpreted callee is a nested run of the interpreter (`return 1.5` of an `f64` function:
    // 220 instructions a call from a compiled loop, against 30 or so). So is a small function that
    // makes a struct (a `NewStruct`), whatever its parameters say: a vector's `sub(a: Vec3, b:
    // Vec3)` is called from typed code too, which then enters it directly (bench/typed/nbody.ts:
    // its two calls per pair of bodies through the VM, 173 ms; compiled, 152).
    let small_typed = (p.sig.as_ref().is_some_and(|s| s.typed()) || news > 0) && ins.len() <= SMALL_TYPED;
    let forced = FORCED.get() == p as *const Proto;
    if std::env::var_os("TSUN_DERE_ALL").is_none() && p.struct_fields.is_empty() && !small_typed && !forced {
        if typed == 0 {
            return Err("no typed opcode".to_string());
        }
        if typed * 10 < ins.len() {
            return Err(format!("typed opcodes under a tenth ({typed} of {})", ins.len()));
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
    // `Proto::sig`): compiled code reads them so at its entry (`codegen.rs`, `run`).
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
    };
    plan.intrinsics = intrinsics(&plan, p);
    plan.natives = natives(&plan, p);
    plan.direct = direct_calls(&plan, p);
    for i in plan.ins.iter_mut() {
        i.call_ret = plan.direct.get(&i.pc).filter(|d| d.callee.is_some() && d.ret != Ty::Dyn).map(|d| d.ret);
    }
    plan.invariant = invariant_receivers(&plan, p);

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
/// its reads and constants. Code generation follows it exactly (`codegen.rs` asserts that it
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
        Class::GetFieldNum { .. } => {
            load(st, i.b())?;
            write(st, i.a(), Rep::Float)?;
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
    }
    Ok(None)
}

// -------------------------------------------------------------------------------------------------
// Liveness

/// A set of registers (a frame has at most 256).
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub struct Regs([u64; 4]);

impl Regs {
    pub fn has(&self, r: usize) -> bool {
        r < 256 && self.0[r / 64] & (1 << (r % 64)) != 0
    }
    fn add(&mut self, r: usize) {
        if r < 256 {
            self.0[r / 64] |= 1 << (r % 64);
        }
    }
    fn remove(&mut self, r: usize) {
        if r < 256 {
            self.0[r / 64] &= !(1 << (r % 64));
        }
    }
    fn union(&mut self, o: &Regs) {
        for k in 0..4 {
            self.0[k] |= o.0[k];
        }
    }
    fn all(n: usize) -> Regs {
        let mut r = Regs::default();
        for i in 0..n {
            r.add(i);
        }
        r
    }
}

/// What an instruction reads, and what it writes on its fall-through edge and on its jump edge
/// (an instruction that writes only on one edge, a guarded read, writes nothing on the other).
struct UseDef {
    uses: Regs,
    def_fall: Regs,
    def_jump: Regs,
}

fn use_def(w: u32, p: &Proto, nregs: usize) -> UseDef {
    let (a, b, c) = (opcode::a(w), opcode::b(w), opcode::c(w));
    let set = |rs: &[usize]| {
        let mut s = Regs::default();
        for &r in rs {
            s.add(r);
        }
        s
    };
    let both = |uses: &[usize], defs: &[usize]| UseDef { uses: set(uses), def_fall: set(defs), def_jump: set(defs) };
    let fall_only = |uses: &[usize], defs: &[usize]| UseDef { uses: set(uses), def_fall: set(defs), def_jump: Regs::default() };
    let window = |n: usize| {
        let mut v = vec![a];
        v.extend(a + 3..a + 4 + n);
        v
    };
    match classify(w, p) {
        Class::F(_, rhs) | Class::W(_, rhs) => both(&if rhs == Rhs::Reg { vec![b, c] } else { vec![b] }, &[a]),
        Class::WToF | Class::ToF64 | Class::ToI32 | Class::Move | Class::GetCell | Class::GetProp | Class::LenW => match classify(w, p) {
            Class::LenW => fall_only(&[b], &[a]),
            _ => both(&[b], &[a]),
        },
        Class::JF(j) | Class::JW(j) => both(&if j.k { vec![a] } else { vec![a, b] }, &[]),
        Class::LoadI | Class::LoadK | Class::LoadKRef | Class::LoadPrim | Class::GetMod | Class::GetUp | Class::GetGlobal => both(&[], &[a]),
        Class::SetMod | Class::SetUp | Class::Truthy { .. } | Class::Nil { .. } | Class::TypeIs { .. } => both(&[a], &[]),
        Class::SetCell | Class::SetProp => both(&[a, b], &[]),
        Class::Eq { k, .. } => both(&if k { vec![a] } else { vec![a, b] }, &[]),
        Class::NewEnd => both(&[a, c], &[a, c]),
        Class::GetField(_) => fall_only(&[b], &[a]),
        Class::SetField(_) => both(&[a, b], &[]),
        Class::GetDense(_) | Class::GetTyped(_) => fall_only(&[b, c], &[a]),
        Class::SetDense(_) | Class::SetTyped(_) | Class::SetElem | Class::SetNum { .. } => both(&[a, b, c], &[]),
        Class::GetNum { imm, .. } | Class::GetElem { imm } => both(&if imm { vec![b] } else { vec![b, c] }, &[a]),
        Class::GetFieldNum { .. } => both(&[b], &[a]),
        Class::GetNums | Class::GetElems => both(&[b], &(a..a + (c >> 4) + 1).collect::<Vec<_>>()),
        Class::Arith(_, rhs) => both(&if rhs == Rhs::Reg { vec![b, c] } else { vec![b] }, &[a]),
        Class::Neg => both(&[b], &[a]),
        Class::NewArr | Class::NewObj => {
            let mut defs: Vec<usize> = (b..b + c).collect();
            defs.push(a);
            both(&(b..b + c).collect::<Vec<_>>(), &defs)
        }
        Class::ToDense => both(&[a], &[]),
        Class::NewTarget | Class::NewArrK => both(&[], &[a]),
        Class::TypeOf => both(&[b], &[a]),
        Class::LooseEq { .. } => both(&[a, b], &[]),
        Class::Cmp(j) => both(&if j.k { vec![a] } else { vec![a, b] }, &[]),
        // `CallT` writes its callee and `this` itself.
        Class::Call if opcode::op_of(w) == Op::CallT => both(&(a + 4..a + 4 + call_args(w, p)).collect::<Vec<_>>(), &[a]),
        Class::CallI { n, .. } => both(&(a + 4..a + 4 + n as usize).collect::<Vec<_>>(), &[a]),
        Class::Call => both(&window(b), &[a]),
        Class::New => both(&window(b), &[a, c]),
        Class::NewStruct => {
            let mut uses = vec![a];
            uses.extend(a + 4..a + 4 + b);
            fall_only(&uses, &[c])
        }
        Class::Ret => both(&[a], &[]),
        Class::Jmp | Class::RetUndef => both(&[], &[]),
        Class::Step => {
            let e = effects(w);
            if e.all {
                UseDef { uses: Regs::all(nregs), def_fall: Regs::default(), def_jump: Regs::default() }
            } else if jump_target_of(w) {
                fall_only(&e.reads, &[])
            } else {
                both(&e.reads, &e.writes)
            }
        }
        // What leaves may be followed by anything the interpreter does.
        Class::Exit => UseDef { uses: Regs::all(nregs), def_fall: Regs::default(), def_jump: Regs::default() },
    }
}

/// The opcode of `w` has a jump edge.
fn jump_target_of(w: u32) -> bool {
    let op = opcode::op_of(w);
    op == Op::Jmp || matches!(opcode::form(op).aux, Aux::Jump | Aux::Field | Aux::Struct)
}

/// The registers live before each instruction of the function (every instruction, not only the
/// ones compiled code runs: after an exit the interpreter runs the rest), by pc. A register is
/// live where some path from there reads it before writing it; an instruction inside a `try`
/// may go to its handler, which writes the exception's register. An instruction the rules do not
/// know reads every register.
pub fn liveness(p: &Proto) -> Result<HashMap<usize, Regs>, String> {
    let code = &p.code;
    let nregs = p.nregs as usize;
    let mut pcs = Vec::new();
    let mut pc = 0;
    while pc < code.len() {
        pcs.push(pc);
        pc += opcode::len(opcode::op_of(code[pc]));
    }
    let info: Vec<(UseDef, Option<usize>, Option<usize>)> = pcs
        .iter()
        .map(|&pc| {
            let w = opcode::generic(code[pc]);
            let op = opcode::op_of(w);
            let ud = use_def(w, p, nregs);
            let class = classify(w, p);
            let ends = matches!(class, Class::Jmp | Class::Ret | Class::RetUndef) || matches!(op, Op::Throw | Op::Halt);
            let fall = (!ends).then(|| pc + opcode::len(op));
            let jump = jump_target(code, pc, op).ok().flatten();
            (ud, fall, jump)
        })
        .collect();
    let mut live: HashMap<usize, Regs> = pcs.iter().map(|&pc| (pc, Regs::default())).collect();
    loop {
        let mut changed = false;
        for (n, &pc) in pcs.iter().enumerate().rev() {
            let (ud, fall, jump) = &info[n];
            let mut out = ud.uses;
            let edge = |to: Option<usize>, defs: &Regs, out: &mut Regs| {
                if let Some(to) = to
                    && let Some(l) = live.get(&to)
                {
                    let mut l = *l;
                    for k in 0..4 {
                        l.0[k] &= !defs.0[k];
                    }
                    out.union(&l);
                }
            };
            edge(*fall, &ud.def_fall, &mut out);
            edge(*jump, &ud.def_jump, &mut out);
            for h in p.handlers.iter().filter(|h| (h.start as usize) <= pc && pc < h.end as usize) {
                let mut l = live.get(&(h.target as usize)).copied().unwrap_or_default();
                l.remove(h.reg as usize);
                out.union(&l);
            }
            if live[&pc] != out {
                live.insert(pc, out);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    Ok(live)
}

/// Whether any instruction of `p` may read `this` (R[0]): one that reads it, or one that may read
/// any register (a step the rules do not list, an exit: the interpreter after it). A direct call of
/// a function that cannot leaves the slot as it is (`codegen.rs`, `direct`).
pub fn reads_this(p: &Proto) -> bool {
    let nregs = p.nregs as usize;
    let mut pc = 0;
    while pc < p.code.len() {
        let w = opcode::generic(p.code[pc]);
        if use_def(w, p, nregs).uses.has(0) {
            return true;
        }
        pc += opcode::len(opcode::op_of(w));
    }
    false
}

/// The registers that hold what they held at the entry wherever compiled code runs: `this` and the
/// parameters (which arrive in the frame) that no instruction compiled code executes writes. A
/// step that may write any register, and a call or `new` whose window holds the register (it is
/// dead after them), count as writes; an instruction compiled code leaves at does not (the
/// interpreter runs it, and compiled code never resumes in that activation). Of those, the ones an
/// element access reads as its array. A typed array's kind, element type, data and length never
/// change while it lives (no buffer moves, shrinks or detaches: `typedarray.rs`), so what compiled
/// code finds of such a register at its entry holds throughout (codegen.rs, `facts`): the image
/// loops' arrays are parameters, tested once instead of at every access.
fn invariant_receivers(plan: &Plan, p: &Proto) -> Vec<usize> {
    let nregs = p.nregs as usize;
    let mut written = Regs::default();
    let mut recv = Regs::default();
    for i in &plan.ins {
        match i.class {
            Class::Exit | Class::Ret | Class::RetUndef => continue,
            Class::Call | Class::New | Class::NewStruct | Class::CallI { .. } => (i.a()..nregs).for_each(|r| written.add(r)),
            Class::Step if effects(i.w).all => return Vec::new(),
            Class::GetTyped(_) | Class::GetNum { .. } | Class::GetElem { .. } => recv.add(i.b()),
            Class::SetTyped(_) | Class::SetNum { .. } | Class::SetElem => recv.add(i.a()),
            _ => {}
        }
        let ud = use_def(i.w, p, nregs);
        written.union(&ud.def_fall);
        written.union(&ud.def_jump);
    }
    (0..=p.nparams as usize).filter(|&r| r < nregs && recv.has(r) && !written.has(r)).collect()
}

/// The last instruction of the block's range `r` before `n` that writes R[`reg`] (or may write any
/// register), if it is the one that does.
fn def_before<'a>(plan: &'a Plan, p: &Proto, r: core::ops::Range<usize>, n: usize, reg: usize) -> Option<&'a Ins> {
    plan.ins[r.start..n].iter().rev().find(|j| {
        let ud = use_def(j.w, p, p.nregs as usize);
        ud.def_fall.has(reg) || (ud.uses == Regs::all(p.nregs as usize))
    })
}

/// The calls of typed arrays' builtins compiled code makes in a form of its own (`NativeCall`): a
/// `CallM` of one argument whose callee was read in the same block as a property named `from` or
/// `set`, a `NewSelf` of one argument whose callee was read from a module slot that holds one of
/// the realm's typed arrays' constructors now.
fn natives(plan: &Plan, p: &Proto) -> HashMap<usize, NativeCall> {
    use tsundere_core::interp::jit::{Builtin, builtin_function, module_slot_value, native_function, typed_constructor_elem};
    let mut out = HashMap::new();
    for bi in 0..plan.starts.len() {
        let r = plan.range(bi);
        for n in r.clone() {
            let i = &plan.ins[n];
            if i.b() != 1 || !matches!(i.op(), Op::CallM | Op::NewSelf) {
                continue;
            }
            let Some(def) = def_before(plan, p, r.clone(), n, i.a()) else { continue };
            if def.a() != i.a() {
                continue;
            }
            if i.op() == Op::CallM && def.class == Class::GetProp {
                let call = match tsundere_core::interp::jit::atom_name(p.code[def.pc + 1]).as_str() {
                    "from" => match (builtin_function(Builtin::TypedFrom), builtin_function(Builtin::ArrayFrom)) {
                        (None, None) => continue,
                        (t, a) => NativeCall::From(t.unwrap_or(0), a.unwrap_or(0)),
                    },
                    "set" => match builtin_function(Builtin::TypedSet) {
                        Some(f) => NativeCall::Set(f),
                        None => continue,
                    },
                    _ => continue,
                };
                out.insert(i.pc, call);
            } else if i.op() == Op::NewSelf && def.class == Class::GetMod {
                // SAFETY: the slot's value is alive while the module is.
                let Some(f) = (unsafe { native_function(module_slot_value(p, opcode::bx(def.w))) }) else { continue };
                let Some(elem) = typed_constructor_elem(f) else { continue };
                let len = def_before(plan, p, r.clone(), n, i.a() + 4).filter(|d| d.class == Class::LoadI && d.a() == i.a() + 4).map(|d| opcode::sbx(d.w));
                out.insert(i.pc, NativeCall::NewTyped { f, elem, len });
            }
        }
    }
    out
}

/// The calls compiled code makes itself (`Direct`): every `Call` and `CallM` but those of a `Math`
/// function or a typed array's builtin compiled code tries first (`intrinsics`, `natives`). A call
/// whose callee the block read last from a typed function's module slot calls that function.
fn direct_calls(plan: &Plan, p: &Proto) -> HashMap<usize, Direct> {
    let mut out = HashMap::new();
    for bi in 0..plan.starts.len() {
        let r = plan.range(bi);
        for n in r.clone() {
            let i = &plan.ins[n];
            if i.class != Class::Call || plan.intrinsics.contains_key(&i.pc) || plan.natives.contains_key(&i.pc) {
                continue;
            }
            let mut d = Direct { callee: None, ret: Ty::Dyn, host: None };
            // SAFETY (both): a function of the module, which lives as long as `p`.
            if i.op() == Op::CallT
                && let Some(f) = tsundere_core::interp::jit::slot_function(p, opcode::bx(i.w))
                && let Some(sig) = unsafe { (*f).sig.as_ref() }
            {
                d = Direct { callee: Some(f), ret: sig.ret, host: None };
            } else if i.op() == Op::Call
                && let Some(def) = def_before(plan, p, r.clone(), n, i.a())
                && def.class == Class::GetMod
                && def.a() == i.a()
                && let Some(f) = tsundere_core::interp::jit::slot_function(p, opcode::bx(def.w))
                && let Some(sig) = unsafe { (*f).sig.as_ref() }
                && sig.params.len() == i.b()
            {
                d = Direct { callee: Some(f), ret: sig.ret, host: None };
            } else if i.op() == Op::Call
                && let Some(def) = def_before(plan, p, r.clone(), n, i.a())
                && def.class == Class::GetMod
                && def.a() == i.a()
                && let Some(t) = tsundere_core::interp::jit::import_target(p, opcode::bx(def.w))
            {
                d.host = Some(t);
            }
            out.insert(i.pc, d);
        }
    }
    out
}

/// The calls whose callee was read as a property named like a `Math` function this compiler
/// computes itself (`MathFn`), with as many arguments as it takes: the last instruction before the
/// call that writes the callee, in its block or, when none there does, before it in the code
/// (`Math.sqrt(...)` of a struct method, whose argument's reads have a miss path between). Only a
/// hint: at run time the callee must be the builtin itself (its `Native::f`), or the call is made.
fn intrinsics(plan: &Plan, p: &Proto) -> HashMap<usize, Intrinsic> {
    let mut out = HashMap::new();
    for bi in 0..plan.starts.len() {
        let r = plan.range(bi);
        for n in r.clone() {
            let i = &plan.ins[n];
            // `CallT` reads no callee from R[A].
            if !matches!(i.op(), Op::Call | Op::CallM) {
                continue;
            }
            let a = i.a();
            let writes = |j: &&Ins| {
                let ud = use_def(j.w, p, p.nregs as usize);
                ud.def_fall.has(a) || ud.def_jump.has(a) || (ud.uses == Regs::all(p.nregs as usize))
            };
            let Some(def) = plan.ins[..n].iter().rev().find(writes) else {
                continue;
            };
            if def.class != Class::GetProp || def.a() != a {
                continue;
            }
            let name = tsundere_core::interp::jit::atom_name(p.code[def.pc + 1]);
            let Some(f) = MathFn::of(&name) else { continue };
            if f.arity() != i.b() {
                continue;
            }
            if let Some(native) = tsundere_core::interp::jit::math_function(&name) {
                out.insert(i.pc, Intrinsic { f, native });
            }
        }
    }
    out
}
