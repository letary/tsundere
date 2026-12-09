//! Loads, moves, module slots, captured variables and jumps.

use super::coerce::truthy_slow;
use super::{Ctl, St, branch, next, reg, set};
use crate::object::{Cell, Closure, Header, KIND_CELL, incref_if_heap, upvalues};
use crate::opcode::{Op as O, a, b, bx, c, sbx, sj};
use crate::rt;
use crate::value::Value;
use crate::vm::{MODULE_WORDS, Proto, new_closure};

// ---------------------------------------------------------------------------------------------
// Loads, moves, module slots

/// `Halt`'s B for the return of a call compiled code made (`interp/jit`).
const HALT_JIT: usize = 2;

/// Where a frame that compiled code called returns: a `Halt` that belongs to no function, which
/// ends the nested run the call is (`interp/jit`, "Calls"). The unwinder stops at it too
/// (`throw.rs`).
pub(super) static JIT_RET: [u32; 1] = [crate::opcode::enc_abc(O::Halt, 0, HALT_JIT as u32, 0)];

/// `Halt`: the host's call is done; `Halt 0 1` is where an exception that no handler caught
/// ends (`unwind`); `Halt 0 2` is where a call made by compiled code returns to it (`JIT_RET`),
/// the result already in the caller's register.
#[inline(always)]
pub(super) unsafe fn op_halt(s: &mut St, i: u32) -> Ctl {
    if b(i) != 0 {
        return Ctl::Exit(if b(i) == HALT_JIT { 0 } else { Value::EXCEPTION.0 });
    }
    unsafe {
        let p = reg(s, 0);
        let v = *p;
        *p = Value::UNDEFINED;
        Ctl::Exit(v.0)
    }
}

/// `GetGlobal A C` + atom: R[A] = the property of the global object under a name the compiler
/// found no binding for (what the host put on `globalThis`, or a program did). A name it does
/// not have is a ReferenceError; with C = 1 (`typeof name`) it is undefined.
///
/// The global object is the one of the running function's own context (`context_of_k`), whoever
/// called it and whichever context is current: a late callback of a context the host swapped out
/// reads its own globals, and none once that context is freed (every name is then not defined).
#[inline(always)]
pub(super) unsafe fn op_getglobal(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let v = check!(s, get_global(s.vm, s.base, s.k, *s.pc.add(1), c(i) != 0));
        set(reg(s, a(i)), v);
        s.pc = s.pc.add(2);
        Ctl::Next
    }
}

#[inline(never)]
pub(super) unsafe fn get_global(vm: *mut crate::vm::Vm, base: *mut Value, k: *const Value, atom: u32, quiet: bool) -> Value {
    unsafe {
        let g = (*vm).global_of(crate::vm::context_of_k(k));
        if g.is_object() {
            // The instruction has no cache of its own, and a global object with a host's names
            // is a table (a dictionary shape), which no site's cache is proved by. This one is
            // proved by the state's stamp, or by the address of a tree shape (never changed;
            // `forget_shapes` empties the table when shapes are freed). Without it a bridge the
            // host put on `globalThis` cost two searches of the shape at every use.
            let o: *mut crate::object::Obj = g.ptr();
            let shape = (*o).shape;
            let stamp = if (*shape).dict { (*shape).stamp } else { shape as u64 };
            let hit = (&raw mut (*vm).global_hits).cast::<crate::vm::GlobalHit>().add(atom as usize & (crate::vm::GLOBAL_HITS - 1));
            if stamp != 0 && (*hit).stamp == stamp && (*hit).atom == atom {
                let v = crate::object::slot_value(o, (*hit).slot as usize);
                incref_if_heap(v);
                return v;
            }
            if let Some((holder, slot)) = crate::object::lookup(o, atom) {
                if holder == o && stamp != 0 && (*o).hdr.kind == crate::object::KIND_OBJECT && !(*shape).is_accessor(slot) {
                    *hit = crate::vm::GlobalHit { stamp, atom, slot: slot as u32 };
                }
                return super::get_atom(crate::js::Js::frame(vm, base), g, atom);
            }
        }
        if quiet {
            return Value::UNDEFINED;
        }
        (*vm).throw_error(crate::error::Kind::Reference, &format!("{} is not defined", rt::atom_name(atom)))
    }
}

#[inline(always)]
pub(super) unsafe fn op_move(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let v = *reg(s, b(i));
        incref_if_heap(v);
        set(reg(s, a(i)), v);
        next(s)
    }
}

#[inline(always)]
pub(super) unsafe fn op_loadk(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let v = *s.k.add(bx(i));
        incref_if_heap(v);
        set(reg(s, a(i)), v);
        next(s)
    }
}

#[inline(always)]
pub(super) unsafe fn op_loadi(s: &mut St, i: u32) -> Ctl {
    unsafe {
        set(reg(s, a(i)), Value::int(sbx(i)));
        next(s)
    }
}

#[inline(always)]
pub(super) unsafe fn op_loadprim(s: &mut St, i: u32) -> Ctl {
    unsafe {
        set(reg(s, a(i)), Value::prim(b(i) as u32));
        next(s)
    }
}

/// The running function's module slots: the first word in front of its constants
/// (`Proto::frame_k`). One load from `k`, as it was one from the VM.
#[inline(always)]
pub(super) unsafe fn module_slots(k: *const Value) -> *mut Value {
    unsafe { (*k.sub(MODULE_WORDS)).0 as *mut Value }
}

#[inline(always)]
pub(super) unsafe fn op_getmod(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let v = *module_slots(s.k).add(bx(i));
        incref_if_heap(v);
        set(reg(s, a(i)), v);
        next(s)
    }
}

#[inline(always)]
pub(super) unsafe fn op_setmod(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let v = *reg(s, a(i));
        incref_if_heap(v);
        set(module_slots(s.k).add(bx(i)), v);
        next(s)
    }
}

#[inline(always)]
pub(super) unsafe fn op_closure(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let v = make_closure(s.k, bx(i), s.base);
        set(reg(s, a(i)), v);
        next(s)
    }
}

/// A closure of function `proto` of the running function's module (the second word in front of
/// its constants).
#[inline(never)]
pub(super) unsafe fn make_closure(k: *const Value, proto: usize, base: *mut Value) -> Value {
    unsafe {
        let protos = (*k.sub(MODULE_WORDS - 1)).0 as *mut Proto;
        new_closure(protos.add(proto), base)
    }
}

// ---------------------------------------------------------------------------------------------
// Captured variables: a register holds the variable, a closure holds the cells it captured
//
// A captured variable's register (the verifier's cell kind) holds its value until the first
// closure that captures it is made, and from then on the cell that closure shares: `NewCell`
// writes the variable's start value, `new_closure` moves the value into a new cell, in the
// register, the first time a closure captures it (`boxed`), and `GetCell`, `SetCell` and
// `DerivedRet` read or write whichever the register holds (a cell is never a program value, so
// its tag tells the two apart). Until a closure exists nothing else can reach the variable, so
// it needs no cell; most calls of a function whose variable a closure captures in a rare branch
// make no closure, and then no cell. Compiled code makes its cells at once (`vmj::new_cell`:
// `new_cell`) and reads them as cells: it runs only frames it entered at their start, whose cell
// registers its own `NewCell`s wrote (docs/jit.md).

/// `NewCell` B: the cell is a dynamic variable's, which starts as undefined.
pub const CELL_DYN: u32 = 0;
/// `NewCell` B: an `f64` variable's, which starts as 0.0 (a typed cell holds its type always:
/// an inner function can read it before the declaration runs).
pub const CELL_F64: u32 = 1;
/// `NewCell` B: an `i32` variable's, which starts as 0.
pub const CELL_I32: u32 = 2;

/// What a new cell holds, by `NewCell`'s B (`& 3`: the verifier admits 0..=2).
const CELL_START: [Value; 4] = [Value::UNDEFINED, Value(0), Value::int(0), Value::UNDEFINED];

/// `NewCell A B`: R[A] = a fresh variable of the type B says (`CELL_DYN`, `CELL_F64`,
/// `CELL_I32`), holding undefined or a zero of that type: the value itself, which a closure that
/// captures the variable moves into a cell (`boxed`). The cell R[A] held before (a loop's
/// variable of the last iteration) stays the closures' that captured it.
#[inline(always)]
pub(super) unsafe fn op_newcell(s: &mut St, i: u32) -> Ctl {
    unsafe {
        set(reg(s, a(i)), CELL_START[b(i) & 3]);
        next(s)
    }
}

/// A fresh cell for a variable of the type `kind` says (`NewCell`'s B), owned: compiled code's
/// `NewCell` (`vmj::new_cell`).
#[cfg(feature = "jit")]
#[inline(always)]
pub(crate) unsafe fn new_cell(kind: usize) -> Value {
    unsafe { boxed(CELL_START[kind & 3]) }
}

/// A new cell holding `v` (its count moves into the cell), owned.
#[inline(always)]
pub(crate) unsafe fn boxed(v: Value) -> Value {
    unsafe {
        let cell = rt::alloc(size_of::<Cell>()) as *mut Cell;
        cell.write(Cell { hdr: Header { rc: 1, kind: KIND_CELL, a: 0, b: 0, c: 0 }, value: v });
        Value::cell(cell as *const Header)
    }
}

/// Where the variable a captured variable's register `r` holds is: the register itself, or the
/// value of the cell it holds once a closure captured it.
#[inline(always)]
pub(crate) unsafe fn variable_at(r: *mut Value) -> *mut Value {
    unsafe {
        let c = *r;
        if c.is_cell() { &raw mut (*c.ptr::<Cell>()).value } else { r }
    }
}

/// `GetCell A B`: R[A] = the variable R[B] holds (its value, or the value of its cell).
#[inline(always)]
pub(super) unsafe fn op_getcell(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let v = *variable_at(reg(s, b(i)));
        incref_if_heap(v);
        set(reg(s, a(i)), v);
        next(s)
    }
}

/// `SetCell A B`: the variable R[A] holds (the register, or its cell) takes the value R[B].
#[inline(always)]
pub(super) unsafe fn op_setcell(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let v = *reg(s, b(i));
        incref_if_heap(v);
        set(variable_at(reg(s, a(i))), v);
        next(s)
    }
}

/// The cell B of the running closure.
#[inline(always)]
pub(super) unsafe fn upcell(s: &St, n: usize) -> *mut Cell {
    unsafe { (*upvalues((*s.base.sub(3)).ptr::<Closure>()).add(n)).ptr::<Cell>() }
}

/// `GetUp A B`: R[A] = captured variable B.
#[inline(always)]
pub(super) unsafe fn op_getup(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let v = (*upcell(s, b(i))).value;
        incref_if_heap(v);
        set(reg(s, a(i)), v);
        next(s)
    }
}

/// `SetUp A B`: captured variable B = R[A].
#[inline(always)]
pub(super) unsafe fn op_setup(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let v = *reg(s, a(i));
        incref_if_heap(v);
        set(&raw mut (*upcell(s, b(i))).value, v);
        next(s)
    }
}

// ---------------------------------------------------------------------------------------------
// Jumps

#[inline(always)]
pub(super) unsafe fn op_jmp(s: &mut St, i: u32) -> Ctl {
    s.pc = unsafe { s.pc.offset(1 + sj(i)) };
    Ctl::Next
}

/// ToBoolean; also `Handle::to_boolean`.
#[inline(always)]
pub(crate) fn truthy(v: Value) -> bool {
    if v == Value::TRUE {
        true
    } else if v == Value::FALSE {
        false
    } else {
        truthy_slow(v)
    }
}

const _: () = assert!(crate::opcode::len(O::JmpIf) == super::JUMP_WORDS && crate::opcode::len(O::JmpIfNot) == super::JUMP_WORDS);

#[inline(always)]
pub(super) unsafe fn op_jmpif(s: &mut St, i: u32) -> Ctl {
    unsafe { branch(s, truthy(*reg(s, a(i)))) }
}

#[inline(always)]
pub(super) unsafe fn op_jmpifnot(s: &mut St, i: u32) -> Ctl {
    unsafe { branch(s, !truthy(*reg(s, a(i)))) }
}

