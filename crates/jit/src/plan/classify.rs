//! What each instruction is to the plan: its class, the registers a step touches, its name, a
//! call's arguments, a jump's target.

use super::*;

/// The class of the instruction `w`. Matched by name: opcode numbers may change.
pub(super) fn classify(w: u32, p: &Proto) -> Class {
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
        Op::GetElemFN => GetElemField { imm: false },
        Op::GetElemFNI => GetElemField { imm: true },
        Op::GetPropN => GetPropNum,
        Op::GetFieldD => GetFieldD,
        Op::SetFieldD => SetFieldD,
        Op::MathF => MathF,
        Op::MathNF => MathN,
        Op::StrCodeAt => StrCode,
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
        // An inlined method's guard: a load, a compare and a branch. (An inlined getter's,
        // `GuardGetter`, is a step: its handler's lookup.)
        Op::GuardFn => GuardFn,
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
        | GetElemF | GetElemW | GetElemV | GetTypedF | GetTypedW | GetNumF | GetNumW | GetElemFN => e(&[b, c], &[a]),
        GetNumsF | GetElems => e(&[b], &range(a, (c >> 4) + 1)),
        MathF => e(&range(a + 4, b), &[a]),
        MathNF => e(&range(b, tsundere_core::interp::MATH_FNS[c].1 as usize), &[a]),
        StrCodeAt => e(&[a + 3, a + 4], &[a]),
        Neg | AddK | SubK | MulK | DivK | ModK | AddI | SubI | Incr | ToNum | ToNumeric | BitNot | TypeOf | ToStr | ToKey | GetElemI | DelProp
        | GetFieldF | GetFieldW | GetFieldV | GetLenW | GetNumFI | GetNumWI | GetCell | ToF64 | ToI32 | GetFieldNF | GetFieldNW | GetPropN | GetFieldD | GetElemFNI => e(&[b], &[a]),
        JLt | JLe | JNLt | JNLe | JEq | JNe | JLooseEq | JLooseNe | SetElemF | SetElemW | SetFieldF | SetFieldW | SetFieldD | ArrPush | ArrSpread
        | DefProp | DefField | CopyProps | SetCell => e(&[a, b], &[]),
        // The slots of R[A]'s object, no register.
        InitFields => e(&[a], &[]),
        // The guards of inlined code read R[A] (a value they test) and write nothing.
        GuardFn | GuardGetter => e(&[a], &[]),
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
/// `effects` of `w`, an instruction of `p`, with what the word alone does not say: a `Closure`
/// reads the registers it captures (the cells its function's `Proto::upvals` name in the
/// creating frame) where the frame has them, and writes them (a register that still holds its
/// variable's value is given a cell: `interp/base.rs`, "Captured variables"). Compiled code may
/// hold such a cell uncounted in a register whose slot holds the variable's value (`Move r1 r3`
/// of a parameter made a cell), and its function's frame has the value there; a callee's body
/// inlined in its caller has nothing there (codegen, `inline.rs`).
pub fn effects_of(w: u32, p: &Proto) -> Effects {
    let mut e = effects(w);
    if opcode::op_of(w) == Op::Closure && !e.all {
        let q = tsundere_core::interp::jit::module_proto(p, opcode::bx(w));
        // SAFETY: a function of the module, which lives as long as `p`.
        for &(reg, r) in unsafe { &(*q).upvals } {
            if reg {
                e.reads.push(r as usize);
                e.writes.push(r as usize);
            }
        }
    }
    e
}

pub fn op_name(w: u32) -> &'static str {
    OP_NAMES[opcode::op_of(w) as usize]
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

/// The jump target of the instruction at `pc`, if it has one: the offset in its AUX word (a
/// conditional jump's, a guarded element access's miss) or its last word (a field's miss), from
/// the next instruction; `Jmp`'s in the word itself.
pub(super) fn jump_target(code: &[u32], pc: usize, op: Op) -> Result<Option<usize>, String> {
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
        a if a.has_miss() => to(opcode::miss_offset(word(next - 1)?)),
        _ => Ok(None),
    }
}
