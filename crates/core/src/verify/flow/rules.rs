//! The rules of each instruction (`Walker::step`): what it reads, which must hold the kinds the
//! interpreter's handler assumes, and what it writes, on each edge it leaves by. The match is
//! exhaustive: an opcode added without its rules does not compile. The opcodes on values
//! (arithmetic, comparisons, the typed opcodes, strings, properties) are `values.rs`'s.

use super::super::kind::{Content, Kind, Mode, State};
use super::{Jump, Out, Site, Walker, const_kind};
use crate::func::{ASYNC, CLASS, GENERATOR};
use crate::interp::YIELD_DELEGATED;
use crate::opcode::{Op, a, b, bx, c};
use crate::vm::{SlotTy, Ty};

impl Walker<'_> {
    /// The rules of one instruction: its reads checked against `st`, which becomes the state on
    /// its fall-through edge.
    pub(super) fn step(&mut self, pc: usize, op: Op, st: &mut State, handler: bool) -> Result<Out, String> {
        use Op::*;
        let code = &self.p.code;
        let i = code[pc];
        let (a, b, c) = (a(i), b(i), c(i));
        let mut out = Out { fall: true, jump: Jump::None, raise: None };
        match op {
            // Never in a function's code (`structure::not_at_load`).
            Halt | GetterEnd | SetterEnd | GetPropOwn | GetPropProto | GetPropExtra | GetArrLen | GetPropGetter | GetPropPoly
            | SetPropOwn | SetPropExtra | SetPropAdd | SetPropSetter | SetPropPoly | SetPropNum | CallH => {
                return Err("not allowed in a function's code".into());
            }

            // The opcodes on values: `values.rs`.
            Add | Sub | Mul | Div | Mod | Pow | Neg | AddK | SubK | MulK | DivK | ModK | AddI | SubI | Incr | ToNum | ToNumeric
            | BitAnd | BitOr | BitXor | Shl | Shr | UShr | InstanceOf | In | GetElem | GetElemI | GetElemKey | DelElem | BitNot | JLt
            | JLe | JNLt | JNLe | JEq | JNe | JLooseEq | JLooseNe | JLtK | JLeK | JGtK | JGeK | JNLtK | JNLeK
            | JNGtK | JNGeK | JEqK | JNeK | AddF | SubF | MulF | DivF | ModF | AddKF | SubKF | MulKF | DivKF
            | ModKF | JLtF | JLeF | JNLtF | JNLeF | JEqF | JNeF | JLtKF | JLeKF | JGtKF | JGeKF | JNLtKF
            | JNLeKF | JNGtKF | JNGeKF | JEqKF | JNeKF | JLtW | JLeW | JNLtW | JNLeW | JEqW | JNeW | JLtKW
            | JLeKW | JGtKW | JGeKW | JNLtKW | JNLeKW | JNGtKW | JNGeKW | JEqKW | JNeKW | DivW | UShrW
            | BitAndW | BitOrW | BitXorW | ShlW | ShrW | AddWrap | SubWrap | MulWrap | AddIW | SubIW | WToF
            | ToF64 | ToI32 | TypeOf | ToStr | ToKey | StrCat | GetProp | DelProp | SetProp | SetElem
            | NewObj | NewArr | NewArrK | ArrPush | ArrSpread | DefProp | DefField | CopyProps | ReqObj | ObjRest => return self.value(pc, op, st, handler),

            // ---------------------------------------------------------------------------------
            // Loads, moves, module slots, closures

            Move => {
                let k = st.regs[b];
                let Some(copy) = k.copied() else { return Err(format!("r{b} holds {}, which is not copied", k.name())) };
                st.regs[a] = copy;
            }
            LoadK => st.regs[a] = const_kind(self.konst(bx(i))),
            LoadI => st.regs[a] = Kind::I32,
            LoadPrim => {
                // undefined, null, false, true: past them the special tag has the VM's own.
                self.mode(b, 3, "the primitive")?;
                st.regs[a] = Kind::Val;
            }
            GetMod => {
                st.regs[a] = match self.m.slot_types[bx(i)] {
                    SlotTy::Dyn => Kind::Val,
                    SlotTy::F64 => Kind::F64,
                    SlotTy::I32 => Kind::I32,
                    SlotTy::Fn(f) => Kind::TypedFn(f),
                    // The host's function, or undefined: a value.
                    SlotTy::Host(_) => Kind::Val,
                }
            }
            SetMod => match self.m.slot_types[bx(i)] {
                SlotTy::Dyn => self.val(st, a)?,
                SlotTy::F64 => self.f64(st, a)?,
                SlotTy::I32 => self.i32(st, a)?,
                SlotTy::Fn(f) => {
                    if st.regs[a] != Kind::TypedFn(f) {
                        return Err(format!("slot {} holds fn#{f}, but r{a} holds {}", bx(i), st.regs[a].name()));
                    }
                }
                // What a call of it trusts is the link's: nothing else writes it.
                SlotTy::Host(f) => return Err(format!("writes slot {}, import {f}'s", bx(i))),
            },
            Closure => {
                let f = bx(i);
                let q = &self.m.protos[f];
                let mut ups = Vec::with_capacity(q.upvals.len());
                for (j, &(from_reg, index)) in q.upvals.iter().enumerate() {
                    let index = index as usize;
                    if from_reg {
                        // The cell in this frame's register: `new_closure` counts it as one.
                        if index >= self.nregs {
                            return Err(format!("fn#{f} captures r{index}, past the {} registers", self.nregs));
                        }
                        match st.regs[index] {
                            Kind::Cell(k) => ups.push(k),
                            k => return Err(format!("fn#{f} captures r{index} as its variable {j}, which holds {}", k.name())),
                        }
                    } else {
                        // A cell this closure captured.
                        match self.ups.get(index) {
                            Some(k) => ups.push(*k),
                            None => return Err(format!("fn#{f} captures variable {index} of this closure, which has {}", self.ups.len())),
                        }
                    }
                }
                self.sites.push((pc, Site { proto: f, ups }));
                st.regs[a] = if q.sig.as_ref().is_some_and(|s| s.typed()) {
                    Kind::TypedFn(f as u16)
                } else if q.flags & CLASS != 0 {
                    Kind::NewClass(f as u16)
                } else {
                    Kind::Val
                };
            }
            NewCell => {
                // B: what the cell holds for good (`CELL_DYN`, `CELL_F64`, `CELL_I32`).
                st.regs[a] = Kind::Cell(match b as u32 {
                    crate::interp::CELL_DYN => Content::Val,
                    crate::interp::CELL_F64 => Content::F64,
                    crate::interp::CELL_I32 => Content::I32,
                    _ => return Err(format!("B is {b}, no cell type")),
                });
            }
            GetCell => match st.regs[b] {
                Kind::Cell(k) => st.regs[a] = k.kind(),
                k => return Err(format!("r{b} is read as a cell but holds {}", k.name())),
            },
            SetCell => {
                self.val(st, b)?;
                let v = st.regs[b].content();
                match st.regs[a] {
                    Kind::Cell(k) if v.within(k) => {}
                    k => return Err(format!("r{a} is written as a cell of {} but holds {}", v.kind().name(), k.name())),
                }
            }
            GetUp => st.regs[a] = self.ups[b].kind(),
            SetUp => {
                self.val(st, a)?;
                let v = st.regs[a].content();
                if !v.within(self.ups[b]) {
                    return Err(format!("captured variable {b} holds {}, r{a} {}", self.ups[b].kind().name(), v.kind().name()));
                }
            }
            GetGlobal => {
                self.mode(c, 1, "C")?;
                st.regs[a] = Kind::Val;
                out.raise = Self::raise(st, handler);
            }

            // ---------------------------------------------------------------------------------
            // Calls, returns, jumps

            Call | CallM => {
                let result = self.call_args(st, a, b)?;
                if op == CallM {
                    self.val(st, a + 3)?;
                }
                out.raise = Self::call_raise(st, a, handler);
                Self::clobber(st, a, result);
            }
            // `GetMod A Bx` of a typed function's slot and its `Call` with exactly its parameters.
            CallT => {
                let SlotTy::Fn(f) = self.m.slot_types[bx(i)] else {
                    return Err(format!("calls slot {}, which holds no typed function", bx(i)));
                };
                st.regs[a] = Kind::TypedFn(f);
                let result = self.call_args(st, a, self.m.protos[f as usize].nparams as usize)?;
                out.raise = Self::call_raise(st, a, handler);
                Self::clobber(st, a, result);
            }
            // A host function the module imports, with exactly its declared arguments, each in
            // the representation its type says; the result in its own (`imports::ImportSig::typed`).
            CallI => {
                let SlotTy::Host(f) = self.m.slot_types[bx(i)] else {
                    return Err(format!("calls slot {}, which holds no import", bx(i)));
                };
                let Some((args, result)) = self.m.imports.functions.get(f as usize).and_then(|imp| imp.sig.as_ref()).and_then(|s| s.typed()) else {
                    return Err(format!("calls import {f}, whose signature is no typed call's"));
                };
                // The result as its type says, or as any value (a call whose result is dropped).
                let mode = code.get(pc + 1).copied().unwrap_or(u32::MAX);
                let result = if mode == crate::imports::calli_mode(args.len(), result) {
                    result
                } else if mode == crate::imports::calli_mode(args.len(), crate::imports::Rep::Value) {
                    crate::imports::Rep::Value
                } else {
                    return Err(format!("calls import {f} with the mode {mode:#x}, not its signature's"));
                };
                self.range(a, 4 + args.len(), "the call window")?;
                for (j, rep) in args.iter().enumerate() {
                    match rep {
                        crate::imports::Rep::F64 => self.f64(st, a + 4 + j)?,
                        crate::imports::Rep::I32 => self.i32(st, a + 4 + j)?,
                        crate::imports::Rep::Value => self.val(st, a + 4 + j)?,
                    }
                }
                let kind = match result {
                    crate::imports::Rep::F64 => Kind::F64,
                    crate::imports::Rep::I32 => Kind::I32,
                    crate::imports::Rep::Value => Kind::Val,
                };
                out.raise = Self::call_raise(st, a, handler);
                Self::clobber(st, a, kind);
            }
            CallSpread => {
                self.mode(b, 1, "B")?;
                self.range(a, 5, "the call window")?;
                self.val(st, a)?;
                if b == 1 {
                    self.val(st, a + 3)?;
                }
                self.is(st, a + 4, Kind::Arr)?;
                out.raise = Self::call_raise(st, a, handler);
                Self::clobber(st, a, Kind::Val);
            }
            New => {
                self.range(a, 4 + b, "the call window")?;
                // `save` below the window: the constructor's frame starts above it.
                if c >= a {
                    return Err(format!("keeps the object in r{c}, not below the window r{a}"));
                }
                self.val(st, a)?;
                self.val(st, a + 3)?;
                self.vals(st, a + 4, b, "the arguments")?;
                self.construct(st, a, c, handler, &mut out);
            }
            // `New` whose new target, R[A+3], is the callee it copies there.
            NewSelf => {
                self.range(a, 4 + b, "the call window")?;
                if c >= a {
                    return Err(format!("keeps the object in r{c}, not below the window r{a}"));
                }
                self.val(st, a)?;
                self.vals(st, a + 4, b, "the arguments")?;
                self.construct(st, a, c, handler, &mut out);
            }
            // `NewSelf` without the call (`calls::new_struct`): on its fall-through R[C] holds the
            // instance and the window is spent, as after the constructor's return (a field's
            // argument moved out of it); its miss is the `new` as written, with nothing changed.
            NewStruct => {
                self.range(a, 4 + b, "the call window")?;
                if c >= a {
                    return Err(format!("keeps the object in r{c}, not below the window r{a}"));
                }
                self.val(st, a)?;
                self.vals(st, a + 4, b, "the arguments")?;
                out.jump = Jump::Own(st.clone());
                st.regs[c] = Kind::Val;
                Self::clobber(st, a, Kind::Val);
            }
            NewSpread => {
                self.range(a, 5, "the call window")?;
                if c >= a {
                    return Err(format!("keeps the object in r{c}, not below the window r{a}"));
                }
                self.val(st, a)?;
                self.val(st, a + 3)?;
                self.is(st, a + 4, Kind::Arr)?;
                self.construct(st, a, c, handler, &mut out);
            }
            NewEnd => {
                // R[C] = R[A] when that is an object: what `New` left in R[C] otherwise.
                self.val(st, a)?;
                st.regs[c] = st.regs[c].join(Kind::Val);
                st.regs[a] = Kind::Val;
            }
            Ret => {
                // B is the register count the return releases.
                if b != self.nregs {
                    return Err(format!("releases {b} registers of {}", self.nregs));
                }
                match &self.p.sig {
                    Some(s) if self.typed => self.typed_val(st, a, s.ret)?,
                    _ => self.val(st, a)?,
                }
                out.fall = false;
            }
            RetUndef => {
                if b != self.nregs {
                    return Err(format!("releases {b} registers of {}", self.nregs));
                }
                // undefined is no double and no int32: a typed function returns its type.
                match self.p.sig.as_ref().map(|s| s.ret) {
                    Some(Ty::F64) if self.typed => return Err("returns undefined from a function that returns an f64".into()),
                    Some(Ty::I32) if self.typed => return Err("returns undefined from a function that returns an i32".into()),
                    _ => {}
                }
                out.fall = false;
            }
            Throw => {
                self.val(st, a)?;
                out.raise = Self::raise(st, handler);
                out.fall = false;
            }
            Jmp => {
                out.jump = Jump::Same;
                out.fall = false;
            }
            // `InitFields` writes the slots of R[A]'s object, none of the frame's registers.
            JmpIf | JmpIfNot | JmpNil | JmpNotNil | InitFields => {
                self.val(st, a)?;
                out.jump = Jump::Same;
            }
            // B names what `typeof` gives (`interp::TYPEOF_NAMES`).
            JTypeOf | JNTypeOf => {
                self.mode(b, crate::interp::TYPEOF_NAMES.len() - 1, "the type")?;
                self.val(st, a)?;
                out.jump = Jump::Same;
            }

            // ---------------------------------------------------------------------------------
            // Iteration

            IterInit => {
                self.range(a, 2, "the iterator")?;
                self.val(st, a)?;
                out.raise = Self::raise(st, handler);
                st.regs[a] = Kind::IterHead;
                st.regs[a + 1] = Kind::IterState;
            }
            IterNext => {
                // The value on the jump (the loop goes on); nothing written when it is done. A
                // step that raises leaves the iterator finished: still an iterator.
                self.iter(st, b)?;
                out.raise = Self::raise(st, handler);
                let mut j = st.clone();
                j.regs[a] = Kind::Val;
                out.jump = Jump::Own(j);
            }
            IterStep => {
                self.iter(st, b)?;
                out.raise = Self::raise(st, handler);
                st.regs[a] = Kind::Val;
            }
            IterNextPair => {
                // `IterNext` of two values: both on the jump, nothing written when it is done or
                // when it raises (the step's or the value's taking apart: `iter::step_pair`).
                self.iter(st, c)?;
                out.raise = Self::raise(st, handler);
                let mut j = st.clone();
                j.regs[a] = Kind::Val;
                j.regs[b] = Kind::Val;
                out.jump = Jump::Own(j);
            }
            IterRest => {
                self.iter(st, b)?;
                out.raise = Self::raise(st, handler);
                st.regs[a] = Kind::Arr;
            }
            IterClose => {
                self.mode(c, 1, "C")?;
                self.iter(st, a)?;
                out.raise = Self::raise(st, handler);
            }
            ForIn => {
                self.range(a, 3, "the for..in")?;
                self.val(st, a)?;
                st.regs[a] = Kind::ForInKeys;
                st.regs[a + 1] = Kind::ForInPos;
                st.regs[a + 2] = Kind::Val;
            }
            ForInNext => {
                self.range(b, 3, "the for..in")?;
                self.is(st, b, Kind::ForInKeys)?;
                self.is(st, b + 1, Kind::ForInPos)?;
                self.val(st, b + 2)?;
                let mut j = st.clone();
                j.regs[a] = Kind::Val;
                out.jump = Jump::Own(j);
            }
            AsyncIterInit => {
                self.range(a, 2, "the iterator")?;
                self.val(st, a)?;
                out.raise = Self::raise(st, handler);
                st.regs[a + 1] = Kind::Val;
                st.regs[a] = Kind::Val;
            }
            AsyncIterNext => {
                // The iterator moves from R[B] to R[A + 1] before `next` is called.
                self.range(a, 2, "the step")?;
                self.range(b, 2, "the iterator")?;
                self.val(st, b)?;
                self.val(st, b + 1)?;
                st.regs[a + 1] = Kind::Val;
                st.regs[b] = Kind::Val;
                self.val(st, b + 1)?;
                out.raise = Self::raise(st, handler);
                st.regs[a] = Kind::Val;
            }
            AsyncIterStep => {
                self.range(b, 2, "the step")?;
                self.val(st, b)?;
                self.val(st, b + 1)?;
                out.raise = Self::raise(st, handler);
                let mut j = st.clone();
                j.regs[a] = Kind::Val;
                j.regs[c] = Kind::Val;
                j.regs[b + 1] = Kind::Val;
                out.jump = Jump::Own(j);
                st.regs[b + 1] = Kind::Val;
            }
            AsyncIterClose => {
                self.mode(c, 1, "C")?;
                self.range(b, 2, "the iterator")?;
                self.val(st, b)?;
                self.val(st, b + 1)?;
                out.raise = Self::raise(st, handler);
                // The jump: nothing to await (R[A] not written).
                out.jump = Jump::Own(st.clone());
                st.regs[a] = Kind::Val;
            }
            IterCheck => {
                // C = 1 always raises.
                self.mode(c, 1, "C")?;
                if c == 0 {
                    self.val(st, a)?;
                } else {
                    out.fall = false;
                }
                out.raise = Self::raise(st, handler);
            }

            // ---------------------------------------------------------------------------------
            // Generators and async functions

            GenStart | AsyncStart => {
                let f = self.p.flags;
                let ok = if op == GenStart {
                    f & GENERATOR != 0 && f & ASYNC == 0 && c == 0
                } else {
                    f & ASYNC != 0 && c <= 1 && (c == 1) == (f & GENERATOR != 0)
                };
                if !ok {
                    return Err(format!("in a function with flags {f:#x} (C = {c})"));
                }
                // Only once, in the frame a call entered: the frame becomes the generator's.
                if st.mode != Mode::Called {
                    return Err("runs where the frame may be a generator's already".into());
                }
                if op == AsyncStart && handler {
                    // The driver raised after the registers moved out: all undefined.
                    let mut r = st.clone();
                    for k in &mut r.regs {
                        *k = k.join(Kind::Val);
                    }
                    out.raise = Some(r);
                }
                self.suspend(st, b)?;
            }
            Yield => {
                self.resumed(st)?;
                self.mode(c, YIELD_DELEGATED as usize, "C")?;
                self.val(st, a)?;
                if c == YIELD_DELEGATED as usize {
                    self.range(a, 2, "the delegated step")?;
                    self.val(st, a + 1)?;
                }
                self.suspend(st, b)?;
            }
            Resume => {
                // `next` jumps, `return` falls through, both with the value in R[A]; `throw`
                // raises here.
                self.resumed(st)?;
                out.raise = Self::raise(st, handler);
                st.regs[a] = Kind::Val;
                out.jump = Jump::Same;
            }
            ResumeRaw => {
                self.resumed(st)?;
                self.range(a, 2, "the value and the mode")?;
                st.regs[a] = Kind::Val;
                st.regs[a + 1] = Kind::I32;
            }
            Delegate => {
                // R[A] (and on the jump R[A + 1]) out, the iterator at R[B], what was sent at R[C].
                self.range(a, 2, "the step's outcome")?;
                self.iter(st, b)?;
                self.vals(st, c, 2, "what was sent")?;
                out.raise = Self::raise(st, handler);
                let mut j = st.clone();
                j.regs[a] = Kind::Val;
                j.regs[a + 1] = Kind::Val;
                out.jump = Jump::Own(j);
                st.regs[a] = Kind::Val;
            }
            AsyncDelegate => {
                self.vals(st, b, 2, "the iterator")?;
                self.vals(st, c, 2, "what was sent")?;
                out.raise = Self::raise(st, handler);
                st.regs[a] = Kind::Val;
                out.jump = Jump::Same;
            }
            AsyncDelegateStep => {
                self.val(st, a)?;
                out.raise = Self::raise(st, handler);
                st.regs[a] = Kind::Val;
                out.jump = Jump::Same;
            }

            // ---------------------------------------------------------------------------------
            // Classes and constructors

            Class => {
                // The closure `Closure` just made, of a class constructor.
                if !matches!(st.regs[a], Kind::NewClass(_)) {
                    return Err(format!("r{a} holds {}, not a class constructor just made", st.regs[a].name()));
                }
                self.range(a, 2, "the class and its prototype")?;
                if code[pc + 1] & 1 != 0 {
                    self.val(st, b)?;
                }
                out.raise = Self::raise(st, handler);
                st.regs[a] = Kind::Val;
                st.regs[a + 1] = Kind::Val;
            }
            LoadCallee => {
                // A typed function's closure is never a value.
                self.mode(c, 1, "C")?;
                if c == 0 && self.typed {
                    return Err("the closure of a typed function as a value".into());
                }
                st.regs[a] = Kind::Val;
            }
            NewTarget => {
                self.mode(c, 1, "C")?;
                out.raise = Self::raise(st, handler);
                st.regs[a] = Kind::Val;
            }
            CheckThis => {
                self.mode(c, 1, "C")?;
                self.val(st, a)?;
                out.raise = Self::raise(st, handler);
            }
            DerivedRet => {
                // C = 1: `this` is in the cell R[B].
                self.mode(c, 1, "C")?;
                self.val(st, a)?;
                if c == 1 {
                    if !matches!(st.regs[b], Kind::Cell(_)) {
                        return Err(format!("r{b} is read as a cell but holds {}", st.regs[b].name()));
                    }
                } else {
                    self.val(st, b)?;
                }
                out.raise = Self::raise(st, handler);
                st.regs[a] = Kind::Val;
            }
            GetSuper | GetRecv => {
                self.val(st, b)?;
                self.val(st, c)?;
                self.key(st, code[pc + 1])?;
                out.raise = Self::raise(st, handler);
                st.regs[a] = Kind::Val;
            }
            // Any value: it tests that it was given an object.
            SuperBase => {
                self.val(st, b)?;
                st.regs[a] = Kind::Val;
            }
            SetRecv => {
                self.val(st, a)?;
                self.val(st, b)?;
                self.val(st, c)?;
                self.key(st, code[pc + 1])?;
                out.raise = Self::raise(st, handler);
            }

            // ---------------------------------------------------------------------------------
            // Typed fields (`interp/fields.rs`): the receiver is any value (the guard tests
            // it); the field's kind is the opcode's. The miss leaves R[A] as it was.

            GetFieldF | GetFieldW => {
                self.val(st, b)?;
                let miss = st.clone();
                st.regs[a] = if op == GetFieldF { Kind::F64 } else { Kind::I32 };
                out.jump = Jump::Own(miss);
            }
            // A converting read: the slow path's read and conversion can raise.
            GetFieldNF | GetFieldNW | GetPropN => {
                self.val(st, b)?;
                out.raise = Self::raise(st, handler);
                st.regs[a] = Kind::F64;
            }
            // An element's field read and converted (`GetElemFN`: C the key's register,
            // `GetElemFNI`: the index itself): the element's read and the field's can raise.
            GetElemFN | GetElemFNI => {
                self.val(st, b)?;
                if op == GetElemFN {
                    self.val(st, c)?;
                }
                out.raise = Self::raise(st, handler);
                st.regs[a] = Kind::F64;
            }
            SetFieldF | SetFieldW => {
                self.val(st, a)?;
                if op == SetFieldF {
                    self.f64(st, b)?;
                } else {
                    self.i32(st, b)?;
                }
                out.jump = Jump::Same;
            }
            GetFieldV => {
                self.val(st, b)?;
                let miss = st.clone();
                st.regs[a] = Kind::Val;
                out.jump = Jump::Own(miss);
            }
            // A declared field of any kind (`interp/fields.rs`): a property's read or write, whose
            // slow path is the generic one (a getter, a setter, a proxy's trap, a conversion of a
            // typed slot's value, the TypeError of undefined).
            GetFieldD => {
                self.val(st, b)?;
                out.raise = Self::raise(st, handler);
                st.regs[a] = Kind::Val;
            }
            SetFieldD => {
                self.val(st, a)?;
                self.val(st, b)?;
                out.raise = Self::raise(st, handler);
            }

            // ---------------------------------------------------------------------------------
            // Dense arrays and typed arrays (`interp/elements.rs`): the register written on the
            // fall-through edge has the opcode's kind, the miss leaves everything as it was. The
            // index is any value (the guard tests it).

            ToDense => {
                self.mode(b, 1, "the kind")?;
                self.val(st, a)?;
            }
            GetElemF | GetElemW | GetElemV | GetTypedF | GetTypedW => {
                self.val(st, b)?;
                self.val(st, c)?;
                let miss = st.clone();
                st.regs[a] = match op {
                    GetElemF | GetTypedF => Kind::F64,
                    GetElemW | GetTypedW => Kind::I32,
                    _ => Kind::Val,
                };
                out.jump = Jump::Own(miss);
            }
            SetElemF | SetElemW | SetTypedF | SetTypedW => {
                self.val(st, a)?;
                self.val(st, b)?;
                if matches!(op, SetElemF | SetTypedF) {
                    self.f64(st, c)?;
                } else {
                    self.i32(st, c)?;
                }
                out.jump = Jump::Same;
            }
            // The guards of inlined code (`interp/guards.rs`): R[A] is read as a value (any: the
            // guard tests it); both edges have the state as it was. Nothing is written or raised.
            GuardFn | GuardGetter => {
                self.val(st, a)?;
                out.jump = Jump::Same;
            }
            // A typed value written to any receiver: the generic write can raise.
            SetNumF | SetNumW => {
                self.val(st, a)?;
                self.val(st, b)?;
                if op == SetNumF {
                    self.f64(st, c)?;
                } else {
                    self.i32(st, c)?;
                }
                out.raise = Self::raise(st, handler);
            }
            // `Math.f` of the window's arguments (`interp/math.rs`): the arguments are read as
            // values; R[A] is the result where it jumps, as it was where it falls into
            // the call as written. Nothing is raised.
            MathF => {
                let (name, args) = crate::interp::MATH_FNS.get(c).ok_or_else(|| format!("{c} names no Math function"))?;
                if *args as usize != b {
                    return Err(format!("Math.{name} takes {args} arguments here, not {b}"));
                }
                self.range(a, 4 + b, "the window")?;
                for r in a + 4..a + 4 + b {
                    self.val(st, r)?;
                }
                let mut hit = st.clone();
                hit.regs[a] = Kind::Val;
                out.jump = Jump::Own(hit);
            }
            // `+Math.f` of the registers from R[B] (`interp/math.rs`, "MathNF"): the arguments are
            // read as values; R[A] is the result, a double, where it jumps, as it was where it
            // falls into the call as written. Nothing is raised.
            MathNF => {
                let (_, args) = crate::interp::MATH_FNS.get(c).ok_or_else(|| format!("{c} names no Math function"))?;
                self.vals(st, b, *args as usize, "the arguments")?;
                let mut hit = st.clone();
                hit.regs[a] = Kind::F64;
                out.jump = Jump::Own(hit);
            }
            // `s.charCodeAt(i)` of the window's receiver and argument (`interp/strcode.rs`): both
            // read as values; R[A] is the unit, an int32, where it jumps, as it was where it falls
            // into the call as written. Nothing is raised.
            StrCodeAt => {
                self.range(a, 5, "the window")?;
                self.val(st, a + 3)?;
                self.val(st, a + 4)?;
                let mut hit = st.clone();
                hit.regs[a] = Kind::I32;
                out.jump = Jump::Own(hit);
            }
            GetLenW => {
                self.val(st, b)?;
                let miss = st.clone();
                st.regs[a] = Kind::I32;
                out.jump = Jump::Own(miss);
            }
            // The gates of consecutive elements: R[B] is read throughout (the slow path holds it
            // borrowed), so none of the registers written is it; a raise leaves the registers
            // before the element that raised written.
            GetNumsF => {
                let n = (c >> 4) + 1;
                self.range(a, n, "the registers")?;
                if (a..a + n).contains(&b) {
                    return Err(format!("writes r{b}, the array it reads"));
                }
                self.val(st, b)?;
                if handler {
                    let mut r = st.clone();
                    for x in a..a + n {
                        r.regs[x] = r.regs[x].join(Kind::F64);
                    }
                    out.raise = Some(r);
                }
                for x in a..a + n {
                    st.regs[x] = Kind::F64;
                }
            }
            // Consecutive elements: R[B] is read throughout (the slow path holds it borrowed), so
            // none of the registers written is it; a raise leaves the registers before the element
            // that raised written.
            GetElems => {
                let n = (c >> 4) + 1;
                self.range(a, n, "the registers")?;
                if (a..a + n).contains(&b) {
                    return Err(format!("writes r{b}, the array it reads"));
                }
                self.val(st, b)?;
                if handler {
                    let mut r = st.clone();
                    for x in a..a + n {
                        r.regs[x] = r.regs[x].join(Kind::Val);
                    }
                    out.raise = Some(r);
                }
                for x in a..a + n {
                    st.regs[x] = Kind::Val;
                }
            }
            // A gate of an element: the generic read and the conversion can raise.
            GetNumF | GetNumW | GetNumFI | GetNumWI => {
                self.val(st, b)?;
                if matches!(op, GetNumF | GetNumW) {
                    self.val(st, c)?;
                }
                out.raise = Self::raise(st, handler);
                st.regs[a] = if matches!(op, GetNumF | GetNumFI) { Kind::F64 } else { Kind::I32 };
            }

            // ---------------------------------------------------------------------------------
            // Private names: the name's register is any value (the slow paths test it)

            NewPriv => st.regs[a] = Kind::Val,
            DefPriv | SetPriv => {
                self.val(st, a)?;
                self.val(st, b)?;
                self.val(st, c)?;
                out.raise = Self::raise(st, handler);
            }
            GetPriv | HasPriv => {
                self.val(st, b)?;
                self.val(st, c)?;
                out.raise = Self::raise(st, handler);
                st.regs[a] = Kind::Val;
            }
            CheckPriv => {
                // C: static (1), a write (2).
                self.mode(c, 3, "C")?;
                self.val(st, a)?;
                self.val(st, b)?;
                out.raise = Self::raise(st, handler);
            }
        }
        Ok(out)
    }
}
