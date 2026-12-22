//! The interpreter.
//!
//! Every opcode is one `#[inline(always)]` body over the state `St`, in the submodule of its
//! topic; `for_each_op!` below is the one list of them, with the number of words each instruction
//! occupies. It is wrapped twice: as one function per opcode chained with guaranteed tail calls
//! (`tail.rs`: the `tail_dispatch` cfg, which build.rs sets on x86-64 and AArch64), and as the
//! arms of a `loop { match }` (here: every other target, and the `loop-dispatch` feature). Same
//! bodies, so the two are comparable.
//!
//! ```text
//! base     loads, moves, module slots, captured variables, jumps
//! calls    calls, return, `new`, `instanceof`
//! classes  making a class, a constructor's frame, `this` in a derived one, `super`
//! private  private names: `#x` fields, the brand of private methods, `#x in o`
//! numbers  arithmetic and compare-and-jump; coerce: their slow paths and the string opcodes
//! props    named properties and their inline caches; elems: array literals, computed keys and
//!          elements
//! define   defining properties (classes, literals), object spread, `in`, `delete`
//! natives  calling a native function, and the entry points of `Cx` into the property paths
//! typed    the opcodes of the declared types f64 / i32; fields: the guarded reads and writes of
//!          typed fields and of declared fields of any kind; elements: the guarded element reads
//!          and writes of dense
//!          arrays and typed arrays
//! ops      `**`, `==`, the nullish tests and `typeof` tests; iter: for..of / for..in, destructuring;
//!          spread: spread calls and arrays, rest parameters; collections: maps and sets read
//!          where a call (`get`, `has`) or an iterator's `next` would be
//! generator  generators and the frames of async functions; delegate: `yield*`;
//!          iter_async: `for await` and async iterators
//! guards   the guards of inlined code: a method's callee, a getter's accessor
//! throw    raising and the unwinder
//! ```
//!
//! Adding an opcode is its body in its submodule (which imports what it uses), one line in
//! `for_each_op!` (with its operand form), and its rules in the verifier (`verify/flow/rules.rs`:
//! an exhaustive match, so it does not compile without them).
//!
//! Rules a body follows:
//! - A body is `#[inline(always)]`; a rare opcode's is out of line in the loop dispatcher
//!   (`cfg_attr(not(tail_dispatch), inline(never))`: `SuperBase`, `GetRecv`, `SetRecv`,
//!   `GetElemKey`), whose one function grows with every inlined body (those four moved its
//!   `mandelbrot` by 7%, out of line by none).
//! - `St` never escapes by reference into a call that is not inlined: it must stay in registers.
//!   A slow path takes values and returns a value.
//! - A register always holds a valid value, and a write releases what was there (`set`).
//! - A slow path that can raise an exception returns `Value::EXCEPTION` (the thrown value is
//!   pending in the VM); the body tests the result of that slow path only (`check!`), never a
//!   fast path's, and unwinds before it writes anything or moves `pc` (`throw.rs`).
//!
//! Frame layout (a window on the VM's register stack):
//!
//! ```text
//! base[-3]  the callee (the caller's R[A]; the result lands here)
//! base[-2]  return pc        } raw pointers; they read as doubles, so no count is touched
//! base[-1]  the caller's base
//! base[0]   `this`
//! base[1..] parameters, then locals and temporaries
//! ```
//!
//! Slots above a frame's live registers hold either a value that needs no release or a dead
//! reference the frame still owns; both are safe to overwrite through `set`, and `op_ret` releases
//! whatever is left in the callee's window.

use crate::object::decref;
use crate::value::Value;
use crate::vm::Vm;

#[derive(Clone, Copy)]
pub(crate) struct St {
    pub pc: *const u32,
    pub base: *mut Value,
    pub k: *const Value,
    pub vm: *mut Vm,
}

pub(crate) enum Ctl {
    Next,
    Exit(u64),
}

// ---------------------------------------------------------------------------------------------
// Register access

#[inline(always)]
unsafe fn reg(s: &St, n: usize) -> *mut Value {
    unsafe { s.base.add(n) }
}

/// Writes a register, releasing what it held.
#[inline(always)]
pub(crate) unsafe fn set(p: *mut Value, v: Value) {
    unsafe {
        let old = *p;
        *p = v;
        if old.is_heap() {
            decref(old);
        }
    }
}

#[inline(always)]
unsafe fn next(s: &mut St) -> Ctl {
    s.pc = unsafe { s.pc.add(1) };
    Ctl::Next
}

/// The words of a conditional jump: the instruction and the AUX word with its offset. Every
/// opcode that branches checks its table length against it (`cmpjump!`, `base.rs`).
const JUMP_WORDS: usize = 2;

/// A conditional jump: the offset is the AUX word.
#[inline(always)]
unsafe fn branch(s: &mut St, taken: bool) -> Ctl {
    unsafe {
        let off = if taken { *s.pc.add(1) as i32 as isize } else { 0 };
        s.pc = s.pc.offset(JUMP_WORDS as isize + off);
    }
    Ctl::Next
}

/// The result of a slow path that can raise: on `EXCEPTION` the body returns through the
/// unwinder (`throw`), so it is written only around the call of the slow path.
macro_rules! check {
    ($s:expr, $v:expr) => {{
        let v = $v;
        if v == $crate::value::Value::EXCEPTION {
            return $crate::interp::throw::throw($s);
        }
        v
    }};
}


// The macros the bodies share (`numbers`, `typed`): defined before the modules, which see them.

/// `$rr A B C`: R[A] = f(R[B], R[C]); `$rk`: the same with constant C.
macro_rules! arith {
    ($rr:ident, $rk:ident, $f:ident) => {
        #[inline(always)]
        pub(super) unsafe fn $rr(s: &mut St, i: u32) -> Ctl {
            unsafe {
                let r = $f(*reg(s, b(i)), *reg(s, c(i)));
                set(reg(s, a(i)), r);
                next(s)
            }
        }

        #[inline(always)]
        pub(super) unsafe fn $rk(s: &mut St, i: u32) -> Ctl {
            unsafe {
                let r = $f(*reg(s, b(i)), *s.k.add(c(i)));
                set(reg(s, a(i)), r);
                next(s)
            }
        }
    };
}

/// A compare-and-jump on two registers and its form with a constant, named with their opcodes:
/// both lengths are checked against `JUMP_WORDS`, which `branch` assumes.
macro_rules! cmpjump {
    ($rr_op:ident => $rr:ident, $rk_op:ident => $rk:ident, |$x:ident, $y:ident| $e:expr) => {
        const _: () = assert!(
            crate::opcode::len(O::$rr_op) == super::JUMP_WORDS && crate::opcode::len(O::$rk_op) == super::JUMP_WORDS
        );

        #[inline(always)]
        pub(super) unsafe fn $rr(s: &mut St, i: u32) -> Ctl {
            unsafe {
                let $x = *reg(s, a(i));
                let $y = *reg(s, b(i));
                branch(s, $e)
            }
        }

        #[inline(always)]
        pub(super) unsafe fn $rk(s: &mut St, i: u32) -> Ctl {
            unsafe {
                let $x = *reg(s, a(i));
                let $y = *s.k.add(b(i));
                branch(s, $e)
            }
        }
    };
}

/// A compare-and-jump with a constant only (`x > k` is `k < x`; registers swap in the compiler).
macro_rules! cmpjump_k {
    ($rk_op:ident => $rk:ident, |$x:ident, $y:ident| $e:expr) => {
        const _: () = assert!(crate::opcode::len(O::$rk_op) == super::JUMP_WORDS);

        #[inline(always)]
        pub(super) unsafe fn $rk(s: &mut St, i: u32) -> Ctl {
            unsafe {
                let $x = *reg(s, a(i));
                let $y = *s.k.add(b(i));
                branch(s, $e)
            }
        }
    };
}

mod base;
mod calls;
mod classes;
mod coerce;
mod collections;
mod define;
mod delegate;
mod elements;
mod elems;
mod fields;
mod iter;
mod iter_async;
pub(crate) mod math;
pub(crate) mod strcode;
mod natives;
mod numbers;
mod generator;
mod guards;
mod ops;
mod named;
mod poly;
mod private;
mod props;
mod accessors;
mod spread;
mod throw;
mod typed;

pub(crate) use base::{boxed, truthy};
pub use base::{CELL_DYN, CELL_F64, CELL_I32};
pub use calls::{CALL_POLY, CALLH_M, CALLH_MIXED, NEW_STRUCT_FIELDS, NEW_STRUCT_NONE, callh_mark};
pub(crate) use elems::{get_elem_slow, set_elem_slow};
pub use fields::{ELEM_FIELD_I32, ELEM_FIELD_PROP};
pub use classes::SUPER_KEY_REG;
pub use define::{DEF_GETTER, DEF_HIDDEN, DEF_NAME, DEF_PROTO, DEF_SETTER};
pub use private::{PRIV_BRAND, PRIV_FIELD, PRIV_STATIC, PRIV_WRITE};
pub(crate) use private::forget as forget_private;
pub(crate) use define::{delete_key, has_key};
pub use iter::{FOR_IN_REGS, ITER_REGS};
pub(crate) use iter::{close as iter_close, init_with as iter_init_with, step as iter_step};
pub(crate) use natives::{call_native, get_atom, get_str, get_with_receiver, has_index, set_atom};
pub(crate) use poly::clear as clear_poly;
pub use generator::{GenStep, ResumeMode, YIELD_DELEGATED};
pub(crate) use generator::resume as resume_generator;
pub(crate) use spread::REST;
pub(crate) use numbers::strict_eq;
pub use ops::{TYPEOF_BIGINT, TYPEOF_BOOLEAN, TYPEOF_FUNCTION, TYPEOF_NAMES, TYPEOF_NUMBER, TYPEOF_OBJECT, TYPEOF_STRING, TYPEOF_SYMBOL, TYPEOF_UNDEFINED};
pub use typed::{mul_wrap, remf};
pub use math::{MATH_FNS, math_fn};

/// The opcodes, in the order of their numbers: the name, the words an instruction occupies (the
/// opcode word and its AUX or inline-cache words; `opcode::len` reads it from here, the one place
/// it is decided), its operand form (`opcode::Form`: what each field and each AUX word holds,
/// which the verifier and the disassembler decode by), and the body. Hands the list to the macro
/// `$m`: `define_ops` here, the tail-call dispatcher in `tail.rs`.
macro_rules! for_each_op {
    ($m:ident) => {
        $m! {
            Halt(1, abc(No, Mode, No)) => base::op_halt,
            Move(1, abc(Reg, Reg, No)) => base::op_move,
            LoadK(1, abx(Reg, Konst)) => base::op_loadk,
            LoadI(1, abx(Reg, Imm)) => base::op_loadi,
            LoadPrim(1, abc(Reg, Mode, No)) => base::op_loadprim,
            GetMod(1, abx(Reg, Slot)) => base::op_getmod,
            SetMod(1, abx(Reg, Slot)) => base::op_setmod,
            Closure(1, abx(Reg, Func)) => base::op_closure,
            Call(1, abc(Reg, Count, No)) => calls::op_call,
            CallM(1, abc(Reg, Count, No)) => calls::op_callm,
            CallSpread(1, abc(Reg, Mode, No)) => spread::op_callspread,
            Ret(1, abc(Reg, Count, No)) => calls::op_ret,
            RetUndef(1, abc(No, Count, No)) => calls::op_retundef,
            Jmp(1, j()) => base::op_jmp,
            JmpIf(2, abc(Reg, No, No).aux(Aux::Jump)) => base::op_jmpif,
            JmpIfNot(2, abc(Reg, No, No).aux(Aux::Jump)) => base::op_jmpifnot,
            JmpNil(2, abc(Reg, No, No).aux(Aux::Jump)) => ops::op_jmpnil,
            JmpNotNil(2, abc(Reg, No, No).aux(Aux::Jump)) => ops::op_jmpnotnil,
            Add(1, abc(Reg, Reg, Reg)) => numbers::op_add,
            Sub(1, abc(Reg, Reg, Reg)) => numbers::op_sub,
            Mul(1, abc(Reg, Reg, Reg)) => numbers::op_mul,
            Div(1, abc(Reg, Reg, Reg)) => numbers::op_div,
            Mod(1, abc(Reg, Reg, Reg)) => numbers::op_mod,
            AddK(1, abc(Reg, Reg, Konst)) => numbers::op_addk,
            SubK(1, abc(Reg, Reg, Konst)) => numbers::op_subk,
            MulK(1, abc(Reg, Reg, Konst)) => numbers::op_mulk,
            DivK(1, abc(Reg, Reg, Konst)) => numbers::op_divk,
            ModK(1, abc(Reg, Reg, Konst)) => numbers::op_modk,
            Pow(1, abc(Reg, Reg, Reg)) => ops::op_pow,
            AddI(1, abc(Reg, Reg, Imm)) => numbers::op_addi,
            SubI(1, abc(Reg, Reg, Imm)) => numbers::op_subi,
            BitAnd(1, abc(Reg, Reg, Reg)) => numbers::op_bitand,
            BitOr(1, abc(Reg, Reg, Reg)) => numbers::op_bitor,
            BitXor(1, abc(Reg, Reg, Reg)) => numbers::op_bitxor,
            Shl(1, abc(Reg, Reg, Reg)) => numbers::op_shl,
            Shr(1, abc(Reg, Reg, Reg)) => numbers::op_shr,
            UShr(1, abc(Reg, Reg, Reg)) => numbers::op_ushr,
            Neg(1, abc(Reg, Reg, No)) => numbers::op_neg,
            BitNot(1, abc(Reg, Reg, No)) => numbers::op_bitnot,
            JLt(2, abc(Reg, Reg, Mode).aux(Aux::Jump)) => numbers::op_jlt,
            JLe(2, abc(Reg, Reg, Mode).aux(Aux::Jump)) => numbers::op_jle,
            JNLt(2, abc(Reg, Reg, Mode).aux(Aux::Jump)) => numbers::op_jnlt,
            JNLe(2, abc(Reg, Reg, Mode).aux(Aux::Jump)) => numbers::op_jnle,
            JEq(2, abc(Reg, Reg, No).aux(Aux::Jump)) => numbers::op_jeq,
            JNe(2, abc(Reg, Reg, No).aux(Aux::Jump)) => numbers::op_jne,
            JLtK(2, abc(Reg, Konst, No).aux(Aux::Jump)) => numbers::op_jltk,
            JLeK(2, abc(Reg, Konst, No).aux(Aux::Jump)) => numbers::op_jlek,
            JGtK(2, abc(Reg, Konst, No).aux(Aux::Jump)) => numbers::op_jgtk,
            JGeK(2, abc(Reg, Konst, No).aux(Aux::Jump)) => numbers::op_jgek,
            JNLtK(2, abc(Reg, Konst, No).aux(Aux::Jump)) => numbers::op_jnltk,
            JNLeK(2, abc(Reg, Konst, No).aux(Aux::Jump)) => numbers::op_jnlek,
            JNGtK(2, abc(Reg, Konst, No).aux(Aux::Jump)) => numbers::op_jngtk,
            JNGeK(2, abc(Reg, Konst, No).aux(Aux::Jump)) => numbers::op_jngek,
            JEqK(2, abc(Reg, Konst, No).aux(Aux::Jump)) => numbers::op_jeqk,
            JNeK(2, abc(Reg, Konst, No).aux(Aux::Jump)) => numbers::op_jnek,
            JLooseEq(2, abc(Reg, Reg, No).aux(Aux::Jump)) => ops::op_jlooseeq,
            JLooseNe(2, abc(Reg, Reg, No).aux(Aux::Jump)) => ops::op_jloosene,
            NewObj(3, abc(Reg, Reg, Count).aux(Aux::Shape)) => props::op_newobj,
            DefProp(2, abc(Reg, Reg, Mode).aux(Aux::Key)) => define::op_defprop,
            ToKey(1, abc(Reg, Reg, Mode)) => define::op_tokey,
            CopyProps(1, abc(Reg, Reg, No)) => define::op_copyprops,
            ReqObj(1, abc(Reg, No, No)) => iter::op_reqobj,
            ObjRest(1, abc(Reg, Reg, Count)) => iter::op_objrest,
            NewArr(1, abc(Reg, Reg, Count)) => elems::op_newarr,
            NewArrK(1, abx(Reg, Array)) => elems::op_newarrk,
            ArrPush(1, abc(Reg, Reg, No)) => spread::op_arrpush,
            ArrSpread(1, abc(Reg, Reg, No)) => spread::op_arrspread,
            IterInit(1, abc(Reg, No, No)) => iter::op_iterinit,
            IterNext(2, abc(Reg, Reg, No).aux(Aux::Jump)) => iter::op_iternext,
            IterStep(1, abc(Reg, Reg, No)) => iter::op_iterstep,
            IterRest(1, abc(Reg, Reg, No)) => iter::op_iterrest,
            IterClose(1, abc(Reg, No, Mode)) => iter::op_iterclose,
            ForIn(1, abc(Reg, No, No)) => iter::op_forin,
            ForInNext(2, abc(Reg, Reg, No).aux(Aux::Jump)) => iter::op_forinnext,
            GetProp(7, abc(Reg, Reg, No).aux(Aux::PropCache)) => props::op_getprop,
            GetPropOwn(7, abc(Reg, Reg, Mode).aux(Aux::PropCache)) => props::op_getpropown,
            GetPropProto(7, abc(Reg, Reg, Mode).aux(Aux::PropCache)) => props::op_getpropproto,
            GetPropExtra(7, abc(Reg, Reg, Mode).aux(Aux::PropCache)) => props::op_getpropextra,
            GetArrLen(7, abc(Reg, Reg, Mode).aux(Aux::PropCache)) => props::op_getarrlen,
            SetProp(7, abc(Reg, Reg, No).aux(Aux::PropCache)) => props::op_setprop,
            SetPropOwn(7, abc(Reg, Reg, Mode).aux(Aux::PropCache)) => props::op_setpropown,
            SetPropExtra(7, abc(Reg, Reg, Mode).aux(Aux::PropCache)) => props::op_setpropextra,
            SetPropAdd(7, abc(Reg, Reg, Mode).aux(Aux::PropCache)) => props::op_setpropadd,
            GetPropGetter(7, abc(Reg, Reg, Mode).aux(Aux::PropCache)) => accessors::op_getpropgetter,
            SetPropSetter(7, abc(Reg, Reg, Mode).aux(Aux::PropCache)) => accessors::op_setpropsetter,
            GetPropPoly(7, abc(Reg, Reg, Mode).aux(Aux::PropCache)) => poly::op_getproppoly,
            SetPropPoly(7, abc(Reg, Reg, Mode).aux(Aux::PropCache)) => poly::op_setproppoly,
            GenStart(1, abc(No, Count, No)) => generator::op_genstart,
            AsyncStart(1, abc(No, Count, Mode)) => generator::op_asyncstart,
            Yield(1, abc(Reg, Count, Mode)) => generator::op_yield,
            Resume(2, abc(Reg, No, No).aux(Aux::Jump)) => generator::op_resume,
            ResumeRaw(1, abc(Reg, No, No)) => generator::op_resumeraw,
            Delegate(2, abc(Reg, Reg, Reg).aux(Aux::Jump)) => delegate::op_delegate,
            AsyncDelegate(2, abc(Reg, Reg, Reg).aux(Aux::Jump)) => delegate::op_asyncdelegate,
            AsyncDelegateStep(2, abc(Reg, No, No).aux(Aux::Jump)) => delegate::op_asyncdelegatestep,
            AsyncIterInit(1, abc(Reg, No, No)) => iter_async::op_asynciterinit,
            AsyncIterNext(1, abc(Reg, Reg, No)) => iter_async::op_asynciternext,
            AsyncIterStep(2, abc(Reg, Reg, Reg).aux(Aux::Jump)) => iter_async::op_asynciterstep,
            AsyncIterClose(2, abc(Reg, Reg, Mode).aux(Aux::Jump)) => iter_async::op_asynciterclose,
            IterCheck(1, abc(Reg, No, Mode)) => iter_async::op_itercheck,
            GetGlobal(2, abc(Reg, No, Mode).aux(Aux::Atom)) => base::op_getglobal,
            GetterEnd(1, abc(No, No, No)) => accessors::op_getterend,
            SetterEnd(1, abc(No, No, No)) => accessors::op_setterend,
            GetElem(1, abc(Reg, Reg, Reg)) => elems::op_getelem,
            GetElemI(1, abc(Reg, Reg, Imm)) => elems::op_getelemi,
            SetElem(1, abc(Reg, Reg, Reg)) => elems::op_setelem,
            DelProp(2, abc(Reg, Reg, No).aux(Aux::Atom)) => define::op_delprop,
            DelElem(1, abc(Reg, Reg, Reg)) => define::op_delelem,
            NewCell(1, abc(Reg, Mode, No)) => base::op_newcell,
            GetCell(1, abc(Reg, Reg, No)) => base::op_getcell,
            SetCell(1, abc(Reg, Reg, No)) => base::op_setcell,
            GetUp(1, abc(Reg, Up, No)) => base::op_getup,
            SetUp(1, abc(Reg, Up, No)) => base::op_setup,
            AddF(1, abc(Reg, Reg, Reg)) => typed::op_addf,
            AddKF(1, abc(Reg, Reg, Konst)) => typed::op_addkf,
            SubF(1, abc(Reg, Reg, Reg)) => typed::op_subf,
            SubKF(1, abc(Reg, Reg, Konst)) => typed::op_subkf,
            MulF(1, abc(Reg, Reg, Reg)) => typed::op_mulf,
            MulKF(1, abc(Reg, Reg, Konst)) => typed::op_mulkf,
            DivF(1, abc(Reg, Reg, Reg)) => typed::op_divf,
            DivKF(1, abc(Reg, Reg, Konst)) => typed::op_divkf,
            ModF(1, abc(Reg, Reg, Reg)) => typed::op_modf,
            ModKF(1, abc(Reg, Reg, Konst)) => typed::op_modkf,
            JLtF(2, abc(Reg, Reg, No).aux(Aux::Jump)) => typed::op_jltf,
            JLeF(2, abc(Reg, Reg, No).aux(Aux::Jump)) => typed::op_jlef,
            JNLtF(2, abc(Reg, Reg, No).aux(Aux::Jump)) => typed::op_jnltf,
            JNLeF(2, abc(Reg, Reg, No).aux(Aux::Jump)) => typed::op_jnlef,
            JEqF(2, abc(Reg, Reg, No).aux(Aux::Jump)) => typed::op_jeqf,
            JNeF(2, abc(Reg, Reg, No).aux(Aux::Jump)) => typed::op_jnef,
            JLtKF(2, abc(Reg, Konst, No).aux(Aux::Jump)) => typed::op_jltkf,
            JLeKF(2, abc(Reg, Konst, No).aux(Aux::Jump)) => typed::op_jlekf,
            JGtKF(2, abc(Reg, Konst, No).aux(Aux::Jump)) => typed::op_jgtkf,
            JGeKF(2, abc(Reg, Konst, No).aux(Aux::Jump)) => typed::op_jgekf,
            JNLtKF(2, abc(Reg, Konst, No).aux(Aux::Jump)) => typed::op_jnltkf,
            JNLeKF(2, abc(Reg, Konst, No).aux(Aux::Jump)) => typed::op_jnlekf,
            JNGtKF(2, abc(Reg, Konst, No).aux(Aux::Jump)) => typed::op_jngtkf,
            JNGeKF(2, abc(Reg, Konst, No).aux(Aux::Jump)) => typed::op_jngekf,
            JEqKF(2, abc(Reg, Konst, No).aux(Aux::Jump)) => typed::op_jeqkf,
            JNeKF(2, abc(Reg, Konst, No).aux(Aux::Jump)) => typed::op_jnekf,
            DivW(1, abc(Reg, Reg, Reg)) => typed::op_divw,
            JLtW(2, abc(Reg, Reg, No).aux(Aux::Jump)) => typed::op_jltw,
            JLeW(2, abc(Reg, Reg, No).aux(Aux::Jump)) => typed::op_jlew,
            JNLtW(2, abc(Reg, Reg, No).aux(Aux::Jump)) => typed::op_jnltw,
            JNLeW(2, abc(Reg, Reg, No).aux(Aux::Jump)) => typed::op_jnlew,
            JEqW(2, abc(Reg, Reg, No).aux(Aux::Jump)) => typed::op_jeqw,
            JNeW(2, abc(Reg, Reg, No).aux(Aux::Jump)) => typed::op_jnew,
            JLtKW(2, abc(Reg, Konst, No).aux(Aux::Jump)) => typed::op_jltkw,
            JLeKW(2, abc(Reg, Konst, No).aux(Aux::Jump)) => typed::op_jlekw,
            JGtKW(2, abc(Reg, Konst, No).aux(Aux::Jump)) => typed::op_jgtkw,
            JGeKW(2, abc(Reg, Konst, No).aux(Aux::Jump)) => typed::op_jgekw,
            JNLtKW(2, abc(Reg, Konst, No).aux(Aux::Jump)) => typed::op_jnltkw,
            JNLeKW(2, abc(Reg, Konst, No).aux(Aux::Jump)) => typed::op_jnlekw,
            JNGtKW(2, abc(Reg, Konst, No).aux(Aux::Jump)) => typed::op_jngtkw,
            JNGeKW(2, abc(Reg, Konst, No).aux(Aux::Jump)) => typed::op_jngekw,
            JEqKW(2, abc(Reg, Konst, No).aux(Aux::Jump)) => typed::op_jeqkw,
            JNeKW(2, abc(Reg, Konst, No).aux(Aux::Jump)) => typed::op_jnekw,
            AddIW(1, abc(Reg, Reg, Imm)) => typed::op_addiw,
            SubIW(1, abc(Reg, Reg, Imm)) => typed::op_subiw,
            BitAndW(1, abc(Reg, Reg, Reg)) => typed::op_bitandw,
            BitOrW(1, abc(Reg, Reg, Reg)) => typed::op_bitorw,
            BitXorW(1, abc(Reg, Reg, Reg)) => typed::op_bitxorw,
            ShlW(1, abc(Reg, Reg, Reg)) => typed::op_shlw,
            ShrW(1, abc(Reg, Reg, Reg)) => typed::op_shrw,
            UShrW(1, abc(Reg, Reg, Reg)) => typed::op_ushrw,
            WToF(1, abc(Reg, Reg, No)) => typed::op_wtof,
            ToF64(1, abc(Reg, Reg, No)) => typed::op_tof64,
            ToI32(1, abc(Reg, Reg, No)) => typed::op_toi32,
            AddWrap(1, abc(Reg, Reg, Reg)) => typed::op_addwrap,
            SubWrap(1, abc(Reg, Reg, Reg)) => typed::op_subwrap,
            MulWrap(1, abc(Reg, Reg, Reg)) => typed::op_mulwrap,
            TypeOf(1, abc(Reg, Reg, No)) => coerce::op_typeof,
            ToStr(1, abc(Reg, Reg, No)) => coerce::op_tostr,
            ToNum(1, abc(Reg, Reg, No)) => coerce::op_tonum,
            StrCat(1, abc(Reg, Reg, Count)) => coerce::op_strcat,
            Throw(1, abc(Reg, No, No)) => throw::op_throw,
            New(1, abc(Reg, Count, Reg)) => calls::op_new,
            NewSelf(1, abc(Reg, Count, Reg)) => calls::op_newself,
            NewEnd(1, abc(Reg, No, Reg)) => calls::op_newend,
            NewSpread(1, abc(Reg, No, Reg)) => spread::op_newspread,
            InstanceOf(1, abc(Reg, Reg, Reg)) => calls::op_instanceof,
            In(1, abc(Reg, Reg, Reg)) => define::op_in,
            Class(2, abc(Reg, Reg, Count).aux(Aux::ClassInfo)) => classes::op_class,
            LoadCallee(1, abc(Reg, No, Mode)) => classes::op_loadcallee,
            NewTarget(1, abc(Reg, No, Mode)) => classes::op_newtarget,
            CheckThis(1, abc(Reg, No, Mode)) => classes::op_checkthis,
            DerivedRet(1, abc(Reg, Reg, Mode)) => classes::op_derivedret,
            GetSuper(2, abc(Reg, Reg, Reg).aux(Aux::Key)) => classes::op_getsuper,
            NewPriv(2, abc(Reg, No, No).aux(Aux::Atom)) => private::op_newpriv,
            DefPriv(2, abc(Reg, Reg, Reg).aux(Aux::Mode)) => private::op_defpriv,
            GetPriv(5, abc(Reg, Reg, Reg).aux(Aux::PrivCache)) => private::op_getpriv,
            SetPriv(5, abc(Reg, Reg, Reg).aux(Aux::PrivCache)) => private::op_setpriv,
            CheckPriv(5, abc(Reg, Reg, Mode).aux(Aux::PrivCheck)) => private::op_checkpriv,
            HasPriv(2, abc(Reg, Reg, Reg).aux(Aux::Atom)) => private::op_haspriv,
            SuperBase(1, abc(Reg, Reg, No)) => classes::op_superbase,
            GetRecv(2, abc(Reg, Reg, Reg).aux(Aux::Key)) => classes::op_getrecv,
            SetRecv(2, abc(Reg, Reg, Reg).aux(Aux::Key)) => classes::op_setrecv,
            GetElemKey(1, abc(Reg, Reg, Reg)) => elems::op_getelemkey,
            GetFieldF(5, abc(Reg, Reg, Mode).aux(Aux::Field)) => fields::op_getfieldf,
            GetFieldW(5, abc(Reg, Reg, Mode).aux(Aux::Field)) => fields::op_getfieldw,
            SetFieldF(5, abc(Reg, Reg, Mode).aux(Aux::Field)) => fields::op_setfieldf,
            SetFieldW(5, abc(Reg, Reg, Mode).aux(Aux::Field)) => fields::op_setfieldw,
            SetPropNum(7, abc(Reg, Reg, Mode).aux(Aux::PropCache)) => props::op_setpropnum,
            InitFields(2, abc(Reg, No, No).aux(Aux::Jump)) => classes::op_initfields,
            DefField(7, abc(Reg, Reg, No).aux(Aux::PropCache)) => define::op_deffield,
            ToDense(1, abc(Reg, Mode, No)) => elements::op_todense,
            GetElemF(2, abc(Reg, Reg, Reg).aux(Aux::Jump)) => elements::op_getelemf,
            GetElemW(2, abc(Reg, Reg, Reg).aux(Aux::Jump)) => elements::op_getelemw,
            SetElemF(2, abc(Reg, Reg, Reg).aux(Aux::Jump)) => elements::op_setelemf,
            SetElemW(2, abc(Reg, Reg, Reg).aux(Aux::Jump)) => elements::op_setelemw,
            GetElemV(2, abc(Reg, Reg, Reg).aux(Aux::Jump)) => elements::op_getelemv,
            GetLenW(2, abc(Reg, Reg, No).aux(Aux::Jump)) => elements::op_getlenw,
            GetTypedF(2, abc(Reg, Reg, Reg).aux(Aux::Jump)) => elements::op_gettypedf,
            GetTypedW(2, abc(Reg, Reg, Reg).aux(Aux::Jump)) => elements::op_gettypedw,
            SetTypedF(2, abc(Reg, Reg, Reg).aux(Aux::Jump)) => elements::op_settypedf,
            SetTypedW(2, abc(Reg, Reg, Reg).aux(Aux::Jump)) => elements::op_settypedw,
            GetFieldV(5, abc(Reg, Reg, Mode).aux(Aux::Field)) => fields::op_getfieldv,
            GetNumF(1, abc(Reg, Reg, Reg)) => elements::op_getnumf,
            GetNumFI(1, abc(Reg, Reg, Imm)) => elements::op_getnumfi,
            GetNumW(1, abc(Reg, Reg, Reg)) => elements::op_getnumw,
            GetNumWI(1, abc(Reg, Reg, Imm)) => elements::op_getnumwi,
            GetFieldNF(4, abc(Reg, Reg, Mode).aux(Aux::FieldNum)) => fields::op_getfieldnf,
            GetFieldNW(4, abc(Reg, Reg, Mode).aux(Aux::FieldNum)) => fields::op_getfieldnw,
            JTypeOf(2, abc(Reg, Mode, No).aux(Aux::Jump)) => ops::op_jtypeof,
            JNTypeOf(2, abc(Reg, Mode, No).aux(Aux::Jump)) => ops::op_jntypeof,
            SetNumF(1, abc(Reg, Reg, Reg)) => elements::op_setnumf,
            SetNumW(1, abc(Reg, Reg, Reg)) => elements::op_setnumw,
            NewStruct(6, abc(Reg, Count, Reg).aux(Aux::Struct)) => calls::op_newstruct,
            GetNumsF(1, abc(Reg, Reg, Mode)) => elements::op_getnumsf,
            GetElems(1, abc(Reg, Reg, Mode)) => elems::op_getelems,
            Incr(1, abc(Reg, Reg, Imm)) => numbers::op_incr,
            ToNumeric(1, abc(Reg, Reg, No)) => coerce::op_tonumeric,
            CallT(1, abx(Reg, Slot)) => calls::op_callt,
            CallH(1, abc(Reg, Count, Mode)) => calls::op_callh,
            CallI(2, abx(Reg, Slot).aux(Aux::Mode)) => calls::op_calli,
            GetPropN(4, abc(Reg, Reg, Mode).aux(Aux::FieldNum)) => fields::op_getpropn,
            MathF(2, abc(Reg, Count, Mode).aux(Aux::Jump)) => math::op_mathf,
            MathNF(2, abc(Reg, Reg, Mode).aux(Aux::Jump)) => math::op_mathnf,
            StrCodeAt(2, abc(Reg, No, No).aux(Aux::Jump)) => strcode::op_strcodeat,
            IterNextPair(2, abc(Reg, Reg, Reg).aux(Aux::Jump)) => iter::op_iternextpair,
            GuardFn(3, abc(Reg, No, No).aux(Aux::FnGuard)) => guards::op_guardfn,
            GuardGetter(9, abc(Reg, No, No).aux(Aux::GetterGuard)) => guards::op_guardgetter,
            GetFieldD(4, abc(Reg, Reg, Mode).aux(Aux::FieldNum)) => fields::op_getfieldd,
            SetFieldD(4, abc(Reg, Reg, Mode).aux(Aux::FieldNum)) => fields::op_setfieldd,
            GetElemFN(5, abc(Reg, Reg, Reg).aux(Aux::ElemField)) => fields::op_getelemfn,
            GetElemFNI(5, abc(Reg, Reg, Imm).aux(Aux::ElemField)) => fields::op_getelemfni,
        }
    };
}

/// The enum, the names, the lengths, the operand forms, and the loop dispatcher.
macro_rules! define_ops {
    ($($name:ident($len:literal, $form:expr) => $($path:ident)::+,)*) => {
        #[repr(u8)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Op { $($name,)* }

        pub const OP_NAMES: &[&str] = &[$(stringify!($name),)*];

        /// The words each instruction occupies, by opcode (`opcode::len`).
        pub const OP_LEN: &[u8] = &[$($len,)*];

        /// The operand form of each opcode (`opcode::form`).
        pub const OP_FORMS: &[crate::opcode::Form] = {
            use crate::opcode::{Aux, Field::*, abc, abx, j};
            &[$($form,)*]
        };

        // An instruction's length is its word and its AUX words: the two columns agree.
        const _: () = {
            let mut op = 0;
            while op < OP_LEN.len() {
                assert!(OP_LEN[op] as usize == 1 + OP_FORMS[op].aux.words(), "an opcode's length and its form disagree");
                op += 1;
            }
        };

        /// Runs until `Halt`; returns the bits of the value it leaves.
        #[cfg(not(tail_dispatch))]
        pub(crate) fn run(mut s: St) -> u64 {
            loop {
                let i = unsafe { *s.pc };
                let ctl = unsafe {
                    match crate::opcode::op_of_unchecked(i) {
                        $( Op::$name => $($path)::+(&mut s, i), )*
                    }
                };
                if let Ctl::Exit(v) = ctl {
                    return v;
                }
            }
        }
    };
}

for_each_op!(define_ops);

// A file of its own under the `cfg`: the loop build does not enable the nightly features the tail
// calls need, and a gated `become` is rejected even in code a `cfg` removes.
#[cfg(tail_dispatch)]
mod tail;
#[cfg(tail_dispatch)]
pub(crate) use tail::run;

// After `for_each_op!`, which it uses (its steps).
#[cfg(feature = "jit")]
pub mod jit;
