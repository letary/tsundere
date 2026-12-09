//! Arrays, and the VM's small functions compiled code calls.

use super::*;

// ---------------------------------------------------------------------------------------------
// Arrays

/// `NewArr` of `n` values compiled code gathered at `vals` (each gives the array the count it
/// has: a number or a primitive, or a value moved out of the frame): the new array (owned).
///
/// # Safety
///
/// `vals` points to `n` values.
pub unsafe extern "C" fn new_array(vals: *const u64, n: usize) -> u64 {
    unsafe { Value::object(crate::object::new_array(vals as *const Value, n) as *const Header).0 }
}

/// `NewObj` with the shape `shape` (a word of the instruction) of `n` values compiled code gathered at
/// `vals` (each gives the object the count it has): the new object (owned), its slots past the
/// values undefined, as `op_newobj` makes it.
///
/// # Safety
///
/// `shape` is a literal's shape with room for `n` slots inline; `vals` points to `n` values.
pub unsafe extern "C" fn new_object(shape: u64, vals: *const u64, n: usize) -> u64 {
    unsafe {
        let shape = shape as *mut rt::Shape;
        let cap = (*shape).inline_cap as usize;
        let o = rt::alloc_cell(crate::object::OBJECT_HEAD + 8 * cap) as *mut Object;
        o.write(Object {
            obj: Obj { hdr: Header { rc: 1, kind: crate::object::KIND_OBJECT, a: 0, b: 0, c: 0 }, shape },
            extra: core::ptr::null_mut(),
        });
        let dst = inline_slots(o);
        for j in 0..cap {
            *dst.add(j) = if j < n { Value(*vals.add(j)) } else { Value::UNDEFINED };
        }
        Value::object(o as *const Header).0
    }
}

/// `ToDense` of `x` to the kind `int` says (0 `F64`, 1 `I32`): runs no code.
///
/// # Safety
///
/// `x` is a live value.
pub unsafe extern "C" fn to_dense(x: u64, int: u32) {
    unsafe { crate::dense::make(Value(x), if int == 1 { Ty::I32 } else { Ty::F64 }) }
}

/// The name an atom stands for (a property instruction's), for the JIT to recognise a `Math`
/// function by the name its callee was read under.
pub fn atom_name(atom: u32) -> String {
    rt::atom_name(atom)
}

// ---------------------------------------------------------------------------------------------
// The VM's small functions

/// `strict_eq` (`===`): runs no code.
pub extern "C" fn strict_eq(x: u64, y: u64) -> u32 {
    crate::interp::strict_eq(Value(x), Value(y)) as u32
}

/// `typeof v` (owned): runs no code.
pub extern "C" fn type_of(v: u64) -> u64 {
    crate::string::convert::type_of(Value(v)).0
}

/// IsLooselyEqual (`==`) of two values neither of which needs ToPrimitive (`ops.rs`): runs no
/// code.
pub extern "C" fn loose_eq_primitive(x: u64, y: u64) -> u32 {
    crate::interp::ops::loose_eq_primitive(Value(x), Value(y)) as u32
}

/// ToBoolean: runs no code.
pub extern "C" fn truthy(v: u64) -> u32 {
    crate::interp::truthy(Value(v)) as u32
}

/// Stores `n` registers of the frame at `base`, as `set` does: `pairs` holds each one's index and
/// value (a number or a primitive: no count to take), and the value each replaces is released.
/// What compiled code does before it leaves or runs an instruction that may read any register,
/// out of line: a store is a few instructions inline, this is one call for all of them.
///
/// # Safety
///
/// `pairs` points to `2 * n` words; every index is a register of the frame at `base`.
pub unsafe extern "C" fn store_regs(base: *mut Value, pairs: *const u64, n: usize) {
    unsafe {
        for j in 0..n {
            let r = *pairs.add(2 * j) as usize;
            set(base.add(r), Value(*pairs.add(2 * j + 1)));
        }
    }
}

/// Keeps `n` values compiled code holds with no count of their own (`Rep::Borrowed`: read from a
/// field, a module's slot, another register, and alive only while nothing is released): each gets
/// its count and is stored in its register of the frame at `base`, as `set` does, unless the slot
/// holds that very value already (it was kept before: the count is there). Every value is
/// counted before any store: the value a store releases may be what kept another one alive.
/// Compiled code calls it before anything that may release a value or run code.
///
/// # Safety
///
/// `pairs` points to `2 * n` words, each pair a register of the frame at `base` and a live value.
pub unsafe extern "C" fn keep_regs(base: *mut Value, pairs: *const u64, n: usize) {
    unsafe {
        // A register whose slot already holds the value has its count there.
        let kept = |j: usize| (*base.add(*pairs.add(2 * j) as usize)).0 == *pairs.add(2 * j + 1);
        for j in 0..n {
            if !kept(j) {
                incref_if_heap(Value(*pairs.add(2 * j + 1)));
            }
        }
        // A pair still to store is one whose slot does not hold the value yet: no store here
        // changes another pair's slot.
        for j in 0..n {
            if !kept(j) {
                set(base.add(*pairs.add(2 * j) as usize), Value(*pairs.add(2 * j + 1)));
            }
        }
    }
}

/// What compiled code does where it leaves: the registers it holds outside the frame stored there,
/// by one call whose code at the exit is a store a register. `vals` has each register's value
/// at its own index; `list` names the registers: its first byte how many are uncounted values
/// (`keep_regs`' rule: counted first, each unless its slot holds it already), its second how many
/// are numbers or primitives (stored as `set` stores), then the registers, the uncounted first.
///
/// # Safety
///
/// `list` is such a list of registers of the frame at `base`; `vals` has a value at each.
pub unsafe extern "C" fn leave_regs(base: *mut Value, vals: *const u64, list: *const u8) {
    unsafe {
        let (kept, plain) = (*list as usize, *list.add(1) as usize);
        let reg = |j: usize| *list.add(2 + j) as usize;
        let differs = |r: usize| (*base.add(r)).0 != *vals.add(r);
        for j in 0..kept {
            if differs(reg(j)) {
                incref_if_heap(Value(*vals.add(reg(j))));
            }
        }
        for j in 0..kept + plain {
            let r = reg(j);
            if j >= kept || differs(r) {
                set(base.add(r), Value(*vals.add(r)));
            }
        }
    }
}

/// `TSUN_DERE_BORROW=check`: the value compiled code is about to read from a register that holds
/// it with no count is a live one (its cell not freed, its count not 0), else the process ends
/// with the place (`at`: the function's instruction, `pc << 8 | register`). A cell freed and handed
/// out again passes: a tripwire, not a proof.
///
/// # Safety
///
/// `v` is a value, or the bits of one whose cell was freed (a small cell's page stays mapped; a
/// large cell's memory may be gone, and the read then faults, which tells as much).
pub unsafe extern "C" fn check_kept(v: u64, at: u64) {
    unsafe {
        let v = Value(v);
        if v.is_heap() {
            let h = v.ptr::<Header>();
            if (*h).rc == 0 || (*h).kind == crate::object::KIND_FREE {
                eprintln!("tsundere-jit: an uncounted value was read after it was freed (pc {}, r{})", at >> 8, at & 0xff);
                std::process::abort();
            }
        }
    }
}

/// Releases the heap values in the `n` registers of the frame at `base` that `regs` lists (each
/// slot left undefined): a compiled return's release (`JIT_DONE`) of more registers than it does
/// inline.
///
/// # Safety
///
/// `base` is a frame; `regs` points to `n` of its registers' indices.
pub unsafe extern "C" fn release_list(base: *mut Value, regs: *const u8, n: usize) {
    unsafe {
        for j in 0..n {
            let p = base.add(*regs.add(j) as usize);
            let x = *p;
            if x.is_heap() {
                *p = Value::UNDEFINED;
                crate::object::decref(x);
            }
        }
    }
}

/// `release_list` of the registers `mask` has a bit for (bit r: register r, of the first 64): a
/// compiled return's release with the registers in the call itself. A list is a piece of memory
/// of each function's own, and a program of many functions called in turn found each one cold.
///
/// # Safety
///
/// `base` is a frame of at least as many registers as `mask`'s highest bit.
pub unsafe extern "C" fn release_mask(base: *mut Value, mask: u64) {
    unsafe {
        let mut m = mask;
        while m != 0 {
            let p = base.add(m.trailing_zeros() as usize);
            m &= m - 1;
            let x = *p;
            if x.is_heap() {
                *p = Value::UNDEFINED;
                crate::object::decref(x);
            }
        }
    }
}

/// Gives back a count of a heap value: what `set` does with the value a store replaces.
///
/// `NewCell`'s cell for a variable of the type `kind` says, owned: compiled code makes it with
/// this call, not as a step.
///
/// # Safety
///
/// The VM's thread.
pub unsafe extern "C" fn new_cell(kind: u64) -> u64 {
    unsafe { crate::interp::base::new_cell(kind as usize).0 }
}

/// Whether `IterInit` of the value `x` only starts the VM's own walk of an array
/// (`iter::walks_array`): 1 or 0. Runs no code of the program.
///
/// # Safety
///
/// `x` is a live value.
pub unsafe extern "C" fn walks_array(x: u64) -> u32 {
    unsafe { crate::interp::iter::walks_array(Value(x)) as u32 }
}

/// # Safety
///
/// `v` is a heap value whose count the caller owns.
pub unsafe extern "C" fn release(v: u64) {
    unsafe { crate::object::decref(Value(v)) }
}

/// Makes the `n` slots from `p` hold nothing to release: each heap value there is released and
/// the slot left undefined. Compiled code calls it, from a cold block, before it writes a frame
/// above its registers with plain stores (a direct call's, a host function's lent arguments) and
/// one of the slots it writes holds a heap value: a dead register of an interpreted frame
/// further out, which the frame rules let lie above the frames inside it (docs/interpreter.md,
/// "Frames"). It is dead, so releasing it now is what the owner's next `set` there or its
/// return would do.
///
/// # Safety
///
/// `p..p + n` is on the register stack, above every live register.
pub unsafe extern "C" fn clear_slots(p: *mut Value, n: u64) {
    unsafe {
        for j in 0..n as usize {
            let x = *p.add(j);
            if x.is_heap() {
                *p.add(j) = Value::UNDEFINED;
                crate::object::decref(x);
            }
        }
    }
}
