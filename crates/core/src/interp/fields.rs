//! The typed field instructions of struct classes (ARCHITECTURE.md, "Struct classes"): a read or a
//! write of a field the compiler predicted on a struct, guarded by the receiver's shape.
//!
//!   GetFieldF / GetFieldW / SetFieldF / SetFieldW   [op A B C] [atom] [shape: 2 words] [miss]
//!
//! C is the field's slot, the atom its name, the shape the guard (empty in every file: a cache),
//! the last word the offset of the miss from the next instruction. The guard is the receiver's
//! shape compared with the cached one: then slot C holds a number of the instruction's kind
//! (`structs.rs`), read or written as a raw double / int32 with no test. On any other receiver the
//! slow path proves the receiver's shape (a struct shape whose slot C is the field of that name, of
//! that kind: `structs::is_field`) and caches it, or the instruction jumps to its miss, which is
//! the code as written (a generic read, then what the source does with the value). Neither path
//! raises or runs any code of the program: the miss is the compiler's to take.
//!
//! The kind is the opcode's (`..F` an `F64` slot, `..W` an `I32` one), so the verifier knows what
//! the register holds on the fall-through edge, and the slot is proved at run time, as a property
//! cache's is: the shape proves it, and the cache is filled only by the proof.

use super::props::{cached_shape, write_shape};
use super::{Ctl, St, reg, set};
use crate::object::{KIND_OBJECT, Obj, Object, inline_slots};
use crate::opcode::{Op as O, a, b, c, len};
use crate::value::Value;
use crate::vm::Ty;

/// The words of a field instruction.
const FIELD_LEN: usize = len(O::GetFieldF);
const _: () = assert!(len(O::GetFieldW) == FIELD_LEN && len(O::SetFieldF) == FIELD_LEN && len(O::SetFieldW) == FIELD_LEN && len(O::GetFieldV) == FIELD_LEN);

/// The word of the miss offset.
pub(crate) const FIELD_MISS: usize = FIELD_LEN - 1;

/// Whether `x` has the shape the instruction at `pc` caches, else whether the slow path proves its
/// shape (and caches it): a struct's whose slot `slot` is the field of the instruction's name, of
/// `kind`.
#[inline(always)]
unsafe fn guard(pc: *const u32, x: Value, slot: usize, kind: Ty) -> bool {
    unsafe { x.is_object() && ((*x.ptr::<Obj>()).shape == cached_shape(pc.add(2)) || prove(pc as *mut u32, x, slot, kind)) }
}

#[inline(never)]
unsafe fn prove(pc: *mut u32, x: Value, slot: usize, kind: Ty) -> bool {
    unsafe {
        let o = x.ptr::<Obj>();
        let shape = (*o).shape;
        if (*o).hdr.kind != KIND_OBJECT || !crate::structs::is_field(shape, slot, *pc.add(1), kind) {
            return false;
        }
        // `no-ic` keeps the proof uncached: every receiver takes this path.
        if !cfg!(feature = "no-ic") {
            write_shape(pc.add(2), shape);
        }
        true
    }
}

/// `GetFieldV A B C` + field: R[A] = the data property in inline slot C of R[B], when R[B]'s
/// shape is the cached one, else the slow path proves the shape (a plain object's, not a
/// dictionary's, whose slot C is a data property of the instruction's name) and caches it, or the
/// instruction jumps to its miss. A value of any kind: the receiver of a guarded read
/// (`this.vel.x`), read in a region with no code run (an accessor, a proxy misses).
#[inline(always)]
pub(super) unsafe fn op_getfieldv(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, b(i));
        let slot = if !x.is_object() {
            None
        } else if (*x.ptr::<Obj>()).shape == cached_shape(s.pc.add(2)) {
            Some(c(i))
        } else {
            prove_data(s.pc as *mut u32, x)
        };
        if let Some(slot) = slot {
            let v = *inline_slots(x.ptr::<Object>()).add(slot);
            crate::object::incref_if_heap(v);
            set(reg(s, a(i)), v);
        }
        go(s, slot.is_some())
    }
}

/// The slot `GetFieldV` reads of an object of `x`'s shape: an own data property of its name in an
/// inline slot of a plain object's tree shape, which the instruction then caches (C the slot, the
/// shape the guard).
#[inline(never)]
unsafe fn prove_data(pc: *mut u32, x: Value) -> Option<usize> {
    unsafe {
        let o = x.ptr::<Obj>();
        let shape = (*o).shape;
        if (*o).hdr.kind != KIND_OBJECT || (*shape).dict {
            return None;
        }
        let slot = (*shape).find(*pc.add(1))?;
        if slot >= ((*shape).inline_cap as usize).min(256) || (*shape).is_accessor(slot) {
            return None;
        }
        if !cfg!(feature = "no-ic") {
            super::props::requicken(pc, O::GetFieldV, slot);
            write_shape(pc.add(2), shape);
        }
        Some(slot)
    }
}

/// Past the instruction, or to its miss.
#[inline(always)]
unsafe fn go(s: &mut St, hit: bool) -> Ctl {
    unsafe {
        let off = if hit { 0 } else { *s.pc.add(FIELD_MISS) as i32 as isize };
        s.pc = s.pc.offset(FIELD_LEN as isize + off);
    }
    Ctl::Next
}

/// `GetFieldF A B C` + field: R[A] = the `F64` field in slot C of R[B], or the miss.
#[inline(always)]
pub(super) unsafe fn op_getfieldf(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, b(i));
        let hit = guard(s.pc, x, c(i), Ty::F64);
        if hit {
            set(reg(s, a(i)), *inline_slots(x.ptr::<Object>()).add(c(i)));
        }
        go(s, hit)
    }
}

/// `GetFieldW A B C` + field: R[A] = the `I32` field in slot C of R[B], or the miss.
#[inline(always)]
pub(super) unsafe fn op_getfieldw(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, b(i));
        let hit = guard(s.pc, x, c(i), Ty::I32);
        if hit {
            set(reg(s, a(i)), *inline_slots(x.ptr::<Object>()).add(c(i)));
        }
        go(s, hit)
    }
}

/// `SetFieldF A B C` + field: the `F64` field in slot C of R[A] = the double R[B], or the miss.
/// Nothing is released or counted: both are numbers.
#[inline(always)]
pub(super) unsafe fn op_setfieldf(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, a(i));
        let hit = guard(s.pc, x, c(i), Ty::F64);
        if hit {
            *inline_slots(x.ptr::<Object>()).add(c(i)) = *reg(s, b(i));
        }
        go(s, hit)
    }
}

/// `SetFieldW A B C` + field: the `I32` field in slot C of R[A] = the int32 R[B], or the miss.
#[inline(always)]
pub(super) unsafe fn op_setfieldw(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, a(i));
        let hit = guard(s.pc, x, c(i), Ty::I32);
        if hit {
            *inline_slots(x.ptr::<Object>()).add(c(i)) = *reg(s, b(i));
        }
        go(s, hit)
    }
}
