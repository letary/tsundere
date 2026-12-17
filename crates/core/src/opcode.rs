//! Instruction encoding. One 32-bit word: `op:8 A:8 B:8 C:8`, or `op:8 A:8 Bx:16`, or
//! `op:8 sJ:24`. A conditional jump is followed by an AUX word holding its offset.
//!
//! Jump offsets count words from the instruction that follows the jump (and its AUX word).

pub use crate::interp::Op;

// The encoders check the widths of their fields in debug builds: an operand too wide would
// spill into the next field. The compiler checks them for real where a program can exceed them.

#[inline(always)]
pub const fn enc_abc(op: Op, a: u32, b: u32, c: u32) -> u32 {
    debug_assert!(a <= 0xff && b <= 0xff && c <= 0xff, "an operand wider than 8 bits");
    op as u32 | a << 8 | b << 16 | c << 24
}

#[inline(always)]
pub const fn enc_abx(op: Op, a: u32, bx: u32) -> u32 {
    debug_assert!(a <= 0xff && bx <= 0xffff, "an operand wider than its field");
    op as u32 | a << 8 | bx << 16
}

#[inline(always)]
pub const fn enc_j(op: Op, off: i32) -> u32 {
    debug_assert!(off >= -(1 << 23) && off < (1 << 23), "a jump offset wider than 24 bits");
    op as u32 | (off as u32) << 8
}

/// The opcode of an instruction word; an internal error for a byte that names none (a reader of
/// bytecode that is not the compiler's: the disassembler, the JIT).
#[inline]
pub fn op_of(i: u32) -> Op {
    match decode(i) {
        Some(op) => op,
        None => crate::vm::internal_error("internal error: an invalid opcode"),
    }
}

/// The opcode of an instruction word, unchecked: the dispatcher's form.
///
/// # Safety
///
/// The low byte of `i` is an opcode (the compiler's bytecode, which `Proto::new` vouches for).
#[inline(always)]
pub(crate) unsafe fn op_of_unchecked(i: u32) -> Op {
    unsafe { core::mem::transmute(i as u8) }
}

#[inline(always)]
pub const fn a(i: u32) -> usize {
    ((i >> 8) & 0xff) as usize
}

#[inline(always)]
pub const fn b(i: u32) -> usize {
    ((i >> 16) & 0xff) as usize
}

#[inline(always)]
pub const fn c(i: u32) -> usize {
    (i >> 24) as usize
}

/// C as a signed 8-bit immediate.
#[inline(always)]
pub const fn sc(i: u32) -> i32 {
    (i as i32) >> 24
}

#[inline(always)]
pub const fn bx(i: u32) -> usize {
    (i >> 16) as usize
}

#[inline(always)]
pub const fn sbx(i: u32) -> i32 {
    (i as i32) >> 16
}

#[inline(always)]
pub const fn sj(i: u32) -> isize {
    ((i as i32) >> 8) as isize
}

/// Words the instruction occupies: 1, or more with AUX / inline-cache words. The opcode table
/// (`for_each_op!` in `interp/mod.rs`) says, next to each opcode.
#[inline(always)]
pub const fn len(op: Op) -> usize {
    crate::interp::OP_LEN[op as usize] as usize
}

// ---------------------------------------------------------------------------------------------
// Operand forms: what each field of an instruction holds. The opcode table says it for every
// opcode (`for_each_op!`), so the verifier (`verify.rs`), the disassembler (`dis.rs`) and any
// later reader of bytecode decode an instruction the same way. What an operand must satisfy
// beyond its kind (a register range, the kind of value a register holds) is the verifier's.

/// What one operand field holds.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Field {
    /// Not used: 0.
    No,
    /// A register of the frame.
    Reg,
    /// A number: of registers from a register operand, of arguments, of live registers.
    Count,
    /// An index into the function's constants.
    Konst,
    /// A signed immediate (C as 8 bits, Bx as 16).
    Imm,
    /// Bits or a small number whose meaning is the opcode's (a mode, a flag).
    Mode,
    /// A slot of the module.
    Slot,
    /// A function of the module.
    Func,
    /// A captured variable of the running closure.
    Up,
    /// An array template of the function (`Proto::arrays`).
    Array,
}

/// The fields of the instruction word.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Layout {
    /// `op:8 A:8 B:8 C:8`.
    Abc(Field, Field, Field),
    /// `op:8 A:8 Bx:16`.
    Abx(Field, Field),
    /// `op:8 sJ:24`: a jump, its offset counted from the next instruction.
    J,
}

/// What the words after the instruction word hold.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Aux {
    None,
    /// A conditional jump's offset (signed, from the instruction after the AUX word).
    Jump,
    /// An atom: a property name, or the text of a message.
    Atom,
    /// A property key: an atom, or with the top bit (`interp::SUPER_KEY_REG`) a key register.
    Key,
    /// A mode the opcode defines.
    Mode,
    /// `Class`: bit 0 a heritage, bits 8..16 how many properties its instances get.
    ClassInfo,
    /// `NewObj`: the literal's shape, a pointer in two words.
    Shape,
    /// A named property's: the atom, then the inline cache (shape: 2, slot address: 2, epoch).
    PropCache,
    /// `GetPriv` / `SetPriv`: the cache (key, shape: 2, slot).
    PrivCache,
    /// `CheckPriv`: the cache (key, shape: 2), then the atom of the member's name.
    PrivCheck,
    /// A typed field (`GetFieldF` ...): its name's atom, the cache (shape: 2), then the offset
    /// of the miss (signed, from the next instruction).
    Field,
    /// A typed field read and converted (`GetFieldNF`, `GetFieldNW`): its name's atom, the cache
    /// (shape: 2); no miss: the slow path reads the property itself.
    FieldNum,
    /// An element's field read and converted (`GetElemFN`, `GetElemFNI`): the field's name's atom,
    /// the cache (shape: 2), then the slot the cache was proved for (the low byte) and the field's
    /// kind (0 `F64`, `interp::ELEM_FIELD_I32`, `interp::ELEM_FIELD_PROP`: a property declared
    /// `number`).
    ElemField,
    /// `NewStruct`: the constructor's function, the arguments its fields take (two words, four
    /// bits a field from the low bits of the first, 0xF none), the fields an array is made dense
    /// for (two bits a field: 0 none, 1 `F64`, 2 `I32`), then the offset of the miss (signed,
    /// from the next instruction).
    Struct,
    /// `GuardFn` (an inlined method's guard): the function of the module the callee must be a
    /// closure of, then the offset of the inlined body, where it jumps when that holds (signed,
    /// from the next instruction).
    FnGuard,
    /// `GuardGetter` (an inlined getter's guard): a named property's (the atom, then the inline
    /// cache: shape: 2, slot address: 2, epoch), then the getter's function and the offset of the
    /// inlined body (signed, from the next instruction).
    GetterGuard,
}

impl Aux {
    /// The words it occupies.
    pub const fn words(self) -> usize {
        match self {
            Aux::None => 0,
            Aux::Jump | Aux::Atom | Aux::Key | Aux::Mode | Aux::ClassInfo => 1,
            Aux::Shape | Aux::FnGuard => 2,
            Aux::FieldNum => 3,
            Aux::PrivCache | Aux::PrivCheck | Aux::Field | Aux::ElemField => 4,
            Aux::Struct => 5,
            Aux::PropCache => 6,
            Aux::GetterGuard => 8,
        }
    }

    /// Whether the last word is the offset of a jump from the next instruction: a typed field's
    /// guard's miss, `NewStruct`'s, an inlined body's guard's body.
    pub const fn has_miss(self) -> bool {
        matches!(self, Aux::Field | Aux::Struct | Aux::FnGuard | Aux::GetterGuard)
    }
}

/// An opcode's operand form: its fields and its AUX words.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Form {
    pub layout: Layout,
    pub aux: Aux,
}

impl Form {
    /// The same fields followed by these AUX words.
    pub const fn aux(self, aux: Aux) -> Form {
        Form { layout: self.layout, aux }
    }
}

/// The form `op:8 A:8 B:8 C:8`.
pub const fn abc(a: Field, b: Field, c: Field) -> Form {
    Form { layout: Layout::Abc(a, b, c), aux: Aux::None }
}

/// The form `op:8 A:8 Bx:16`.
pub const fn abx(a: Field, bx: Field) -> Form {
    Form { layout: Layout::Abx(a, bx), aux: Aux::None }
}

/// The form `op:8 sJ:24`.
pub const fn j() -> Form {
    Form { layout: Layout::J, aux: Aux::None }
}

/// The operand form of `op` (`for_each_op!`).
#[inline]
pub const fn form(op: Op) -> Form {
    crate::interp::OP_FORMS[op as usize]
}

/// Whether an instruction of `op` neither raises nor runs code of a program (a call, an
/// accessor, a conversion): a stack never names it, as the frames of a stack are at the
/// instructions that raised or called. The compiler gives a statement made of these no
/// position (`Proto::positions`). Not every such opcode is here: one missing costs a position.
pub fn quiet(op: Op) -> bool {
    use Op::*;
    matches!(
        op,
        Move | LoadK
            | LoadI
            | LoadPrim
            | GetMod
            | SetMod
            | Closure
            | NewCell
            | GetCell
            | SetCell
            | GetUp
            | SetUp
            | Ret
            | RetUndef
            | Jmp
            | JmpIf
            | JmpIfNot
            | JmpNil
            | JmpNotNil
            | JTypeOf
            | JNTypeOf
            | JEq
            | JNe
            | JEqK
            | JNeK
            | NewArr
            | NewArrK
            | NewObj
            | GetFieldF
            | GetFieldW
            | SetFieldF
            | SetFieldW
            | InitFields
            | ToDense
            | GetElemF
            | GetElemW
            | SetElemF
            | SetElemW
            | GetElemV
            | GetLenW
            | GetTypedF
            | GetTypedW
            | SetTypedF
            | SetTypedW
            | GetFieldV
            | NewStruct
            | GuardFn
            | GuardGetter
    )
}

/// The mark the interpreter leaves in a typed field instruction's miss word the first time the
/// instruction takes its miss (`interp::fields::go`): what the value's declaration promised did
/// not hold there once, so the miss is a path of the program (a parameter declared `Vec3 |
/// number[]` that gets an array), and compiled code holds it instead of leaving at it (the JIT's
/// `plan::cold`). The offset is the word's other 31 bits (`miss_offset`).
pub const MISSED: u32 = 1 << 31;

/// The offset in an instruction's miss word (`Aux::has_miss`), from the next instruction: signed,
/// without the interpreter's mark (`MISSED`).
pub fn miss_offset(w: u32) -> isize {
    ((w << 1) as i32 >> 1) as isize
}

/// The word of an instruction in its generic form: a `CallH` as the `Call` or `CallM` the
/// interpreter made it from (`interp/calls.rs`), and those two with C 0 (the interpreter's mark,
/// `CALL_POLY`, cleared); any other word as it is. What a reader that plans from the code (the
/// JIT) decodes, whatever the interpreter made of a site meanwhile.
#[inline]
pub fn generic(i: u32) -> u32 {
    let op = i as u8;
    if op == Op::CallH as u8 {
        let op = if c(i) as u32 & crate::interp::CALLH_M != 0 { Op::CallM } else { Op::Call };
        return op as u32 | (i & 0x00ff_ff00);
    }
    if op == Op::Call as u8 || op == Op::CallM as u8 {
        return i & 0x00ff_ffff;
    }
    i
}

/// The opcode of a word, if its low byte names one (a reader of bytecode that must not trust
/// it: the verifier).
#[inline]
pub fn decode(i: u32) -> Option<Op> {
    if (i as u8 as usize) < crate::interp::OP_NAMES.len() { Some(unsafe { op_of_unchecked(i) }) } else { None }
}

/// The form of `op` for operands known to be doubles (`float`) or int32, if there is one.
pub fn typed(op: Op, float: bool) -> Option<Op> {
    use Op::*;
    Some(match (op, float) {
        (Add, true) => AddF,
        (Sub, true) => SubF,
        (Mul, true) => MulF,
        (Div, true) => DivF,
        (Mod, true) => ModF,
        (AddK, true) => AddKF,
        (SubK, true) => SubKF,
        (MulK, true) => MulKF,
        (DivK, true) => DivKF,
        (ModK, true) => ModKF,
        (JLt, true) => JLtF,
        (JLe, true) => JLeF,
        (JNLt, true) => JNLtF,
        (JNLe, true) => JNLeF,
        (JEq, true) => JEqF,
        (JNe, true) => JNeF,
        (JLtK, true) => JLtKF,
        (JLeK, true) => JLeKF,
        (JGtK, true) => JGtKF,
        (JGeK, true) => JGeKF,
        (JNLtK, true) => JNLtKF,
        (JNLeK, true) => JNLeKF,
        (JNGtK, true) => JNGtKF,
        (JNGeK, true) => JNGeKF,
        (JEqK, true) => JEqKF,
        (JNeK, true) => JNeKF,
        (Div, false) => DivW,
        (JLt, false) => JLtW,
        (JLe, false) => JLeW,
        (JNLt, false) => JNLtW,
        (JNLe, false) => JNLeW,
        (JEq, false) => JEqW,
        (JNe, false) => JNeW,
        (JLtK, false) => JLtKW,
        (JLeK, false) => JLeKW,
        (JGtK, false) => JGtKW,
        (JGeK, false) => JGeKW,
        (JNLtK, false) => JNLtKW,
        (JNLeK, false) => JNLeKW,
        (JNGtK, false) => JNGtKW,
        (JNGeK, false) => JNGeKW,
        (JEqK, false) => JEqKW,
        (JNeK, false) => JNeKW,
        (BitAnd, false) => BitAndW,
        (BitOr, false) => BitOrW,
        (BitXor, false) => BitXorW,
        (Shl, false) => ShlW,
        (Shr, false) => ShrW,
        (AddI, false) => AddIW,
        (SubI, false) => SubIW,
        _ => return None,
    })
}
