//! The rules of the opcodes on values (`Walker::value`, which `step` sends them to): generic
//! arithmetic and comparisons (any values; a conversion can raise), the typed opcodes (their
//! operands are read as raw doubles or int32s, untested), strings, properties and elements,
//! objects and arrays.

use super::super::kind::{Kind, State};
use super::{Jump, Out, Walker};
use crate::opcode::{Op, a, b, c};

impl Walker<'_> {
    pub(super) fn value(&mut self, pc: usize, op: Op, st: &mut State, handler: bool) -> Result<Out, String> {
        use Op::*;
        let code = &self.p.code;
        let i = code[pc];
        let (a, b, c) = (a(i), b(i), c(i));
        let mut out = Out { fall: true, jump: Jump::None, raise: None };
        match op {
            Add | Sub | Mul | Div | Mod | Pow => {
                self.val(st, b)?;
                self.val(st, c)?;
                out.raise = Self::raise(st, handler);
                st.regs[a] = Kind::Val;
            }
            // `-x` of a double is a double (`op_neg`): what `-x` of an f64 compiles to.
            Neg => {
                self.val(st, b)?;
                out.raise = Self::raise(st, handler);
                st.regs[a] = if st.regs[b] == Kind::F64 { Kind::F64 } else { Kind::Val };
            }
            AddK | SubK | MulK | DivK | ModK | AddI | SubI | Incr | ToNum | ToNumeric => {
                self.val(st, b)?;
                out.raise = Self::raise(st, handler);
                st.regs[a] = Kind::Val;
            }
            // An int32 when either operand is a number (with the other a number too, else a
            // TypeError: a BigInt and a number do not mix); two other values may be two BigInts.
            BitAnd | BitOr | BitXor | Shl | Shr => {
                self.val(st, b)?;
                self.val(st, c)?;
                out.raise = Self::raise(st, handler);
                st.regs[a] = if st.regs[b].is_number() || st.regs[c].is_number() { Kind::I32 } else { Kind::Val };
            }
            UShr | InstanceOf | In | GetElem | DelElem => {
                self.val(st, b)?;
                self.val(st, c)?;
                out.raise = Self::raise(st, handler);
                st.regs[a] = Kind::Val;
            }
            // C is the key itself, an int32.
            GetElemI => {
                self.val(st, b)?;
                out.raise = Self::raise(st, handler);
                st.regs[a] = Kind::Val;
            }
            // The value and the key: both written only when it does not raise.
            GetElemKey => {
                self.val(st, b)?;
                self.val(st, c)?;
                self.range(a, 2, "the value and the key")?;
                out.raise = Self::raise(st, handler);
                st.regs[a] = Kind::Val;
                st.regs[a + 1] = Kind::Val;
            }
            // `~x` of a number is an int32; of anything else perhaps a BigInt.
            BitNot => {
                self.val(st, b)?;
                out.raise = Self::raise(st, handler);
                st.regs[a] = if st.regs[b].is_number() { Kind::I32 } else { Kind::Val };
            }
            JLt | JLe | JNLt | JNLe => {
                // C = 1: the operands are the source's swapped.
                self.mode(c, 1, "C")?;
                self.val(st, a)?;
                self.val(st, b)?;
                out.raise = Self::raise(st, handler);
                out.jump = Jump::Same;
            }
            JEq | JNe | JLooseEq | JLooseNe => {
                self.val(st, a)?;
                self.val(st, b)?;
                out.raise = Self::raise(st, handler);
                out.jump = Jump::Same;
            }
            JLtK | JLeK | JGtK | JGeK | JNLtK | JNLeK | JNGtK | JNGeK | JEqK | JNeK => {
                self.val(st, a)?;
                out.raise = Self::raise(st, handler);
                out.jump = Jump::Same;
            }

            // ---------------------------------------------------------------------------------
            // The typed opcodes: their operands are read as raw doubles or int32s, untested

            AddF | SubF | MulF | DivF | ModF => {
                self.f64(st, b)?;
                self.f64(st, c)?;
                st.regs[a] = Kind::F64;
            }
            AddKF | SubKF | MulKF | DivKF | ModKF => {
                self.f64(st, b)?;
                if !self.konst(c).is_double() {
                    return Err(format!("constant {c} is not a double"));
                }
                st.regs[a] = Kind::F64;
            }
            JLtF | JLeF | JNLtF | JNLeF | JEqF | JNeF => {
                self.f64(st, a)?;
                self.f64(st, b)?;
                out.jump = Jump::Same;
            }
            JLtKF | JLeKF | JGtKF | JGeKF | JNLtKF | JNLeKF | JNGtKF | JNGeKF | JEqKF | JNeKF => {
                self.f64(st, a)?;
                if !self.konst(b).is_double() {
                    return Err(format!("constant {b} is not a double"));
                }
                out.jump = Jump::Same;
            }
            JLtW | JLeW | JNLtW | JNLeW | JEqW | JNeW => {
                self.i32(st, a)?;
                self.i32(st, b)?;
                out.jump = Jump::Same;
            }
            JLtKW | JLeKW | JGtKW | JGeKW | JNLtKW | JNLeKW | JNGtKW | JNGeKW | JEqKW | JNeKW => {
                self.i32(st, a)?;
                if !self.konst(b).is_int() {
                    return Err(format!("constant {b} is not an int32"));
                }
                out.jump = Jump::Same;
            }
            DivW | UShrW => {
                self.i32(st, b)?;
                self.i32(st, c)?;
                st.regs[a] = Kind::F64;
            }
            BitAndW | BitOrW | BitXorW | ShlW | ShrW | AddWrap | SubWrap | MulWrap => {
                self.i32(st, b)?;
                self.i32(st, c)?;
                st.regs[a] = Kind::I32;
            }
            // A step the compiler proved cannot overflow: one that does is a RangeError at the
            // step (`interp/typed.rs`), which the verifier cannot rule out and need not.
            AddIW | SubIW => {
                self.i32(st, b)?;
                st.regs[a] = Kind::I32;
            }
            WToF => {
                self.i32(st, b)?;
                st.regs[a] = Kind::F64;
            }
            // The gates: the only typed instructions that test a value.
            ToF64 => {
                self.val(st, b)?;
                out.raise = Self::raise(st, handler);
                st.regs[a] = Kind::F64;
            }
            ToI32 => {
                self.val(st, b)?;
                out.raise = Self::raise(st, handler);
                st.regs[a] = Kind::I32;
            }

            // ---------------------------------------------------------------------------------
            // Strings and conversions

            TypeOf => {
                self.val(st, b)?;
                st.regs[a] = Kind::Val;
            }
            ToStr => {
                self.val(st, b)?;
                out.raise = Self::raise(st, handler);
                st.regs[a] = Kind::Val;
            }
            ToKey => {
                // C = 1: an object only.
                self.mode(c, 1, "C")?;
                self.val(st, b)?;
                out.raise = Self::raise(st, handler);
                st.regs[a] = Kind::Val;
            }
            StrCat => {
                self.vals(st, b, c, "the parts")?;
                out.raise = Self::raise(st, handler);
                st.regs[a] = Kind::Val;
            }

            // ---------------------------------------------------------------------------------
            // Properties, elements, objects and arrays

            GetProp | DelProp => {
                self.val(st, b)?;
                out.raise = Self::raise(st, handler);
                st.regs[a] = Kind::Val;
            }
            SetProp | DefField => {
                self.val(st, a)?;
                self.val(st, b)?;
                out.raise = Self::raise(st, handler);
            }
            SetElem => {
                self.val(st, a)?;
                self.val(st, b)?;
                self.val(st, c)?;
                out.raise = Self::raise(st, handler);
            }
            NewObj => {
                // The C values move into the object (the shape's room for them: `structure`).
                self.vals(st, b, c, "the values")?;
                // A typed literal's number slots take numbers of their kinds (docs/objects.md,
                // "Literal layouts"): the typed instructions read them untested.
                let shape = (code[pc + 1] as u64 | (code[pc + 2] as u64) << 32) as *const crate::rt::Shape;
                // SAFETY: `structure` proved it a literal's shape, which lives for good.
                if let Some(kinds) = unsafe { (*shape).kinds.as_deref() } {
                    for (j, k) in kinds.iter().enumerate().take(c) {
                        self.typed_val(st, b + j, *k)?;
                    }
                }
                for k in &mut st.regs[b..b + c] {
                    *k = Kind::Val;
                }
                st.regs[a] = Kind::Obj;
            }
            NewArr => {
                self.vals(st, b, c, "the elements")?;
                for k in &mut st.regs[b..b + c] {
                    *k = Kind::Val;
                }
                st.regs[a] = Kind::Arr;
            }
            // A copy of a template's values (`structure` checked them and the index): a new
            // array like `NewArr`'s.
            NewArrK => st.regs[a] = Kind::Arr,
            ArrPush | ArrSpread => {
                self.is(st, a, Kind::Arr)?;
                self.val(st, b)?;
                out.raise = Self::raise(st, handler);
            }
            DefProp => {
                // C: a getter (1), a setter (2), hidden (4), named after the key (8); or a
                // literal's `__proto__` (16), alone.
                if (c > 15 && c != 16) || c & 3 == 3 {
                    return Err(format!("mode {c} is no definition"));
                }
                self.val(st, a)?;
                self.val(st, b)?;
                self.key(st, code[pc + 1])?;
                out.raise = Self::raise(st, handler);
            }
            CopyProps => {
                self.is(st, a, Kind::Obj)?;
                self.val(st, b)?;
                out.raise = Self::raise(st, handler);
            }
            ReqObj => {
                self.val(st, a)?;
                out.raise = Self::raise(st, handler);
            }
            ObjRest => {
                // The source and the C keys after it.
                self.vals(st, b, 1 + c, "the source and its keys")?;
                out.raise = Self::raise(st, handler);
                st.regs[a] = Kind::Val;
            }
            _ => unreachable!("`step` sends only the opcodes on values here"),
        }
        Ok(out)
    }
}
