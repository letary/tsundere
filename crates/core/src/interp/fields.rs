//! The typed field instructions (docs/language.md, "Typed fields"): a read or
//! a write of a field declared `f64` / `i32` that the compiler predicted on an instance of its
//! class, guarded by the receiver's shape.
//!
//!   GetFieldF / GetFieldW / SetFieldF / SetFieldW   [op A B C] [atom] [shape: 2 words] [miss]
//!
//! The atom is the field's name, the shape the guard (empty in every file: a cache), C the slot
//! the guard was proved for, the last word the offset of the miss from the next instruction. The
//! guard is the receiver's shape compared with the cached one: then slot C holds a number of the
//! instruction's kind (`structs.rs`), read or written as a raw double / int32 with no test. On any
//! other receiver the slow path proves the receiver's shape (a typed layout with a field of that
//! name and that kind: `structs::slot_of`) and caches it with that field's slot in C, or the
//! instruction jumps to its miss, which is the code as written (a generic read, then what the
//! source does with the value). Neither path raises or runs any code of the program: the miss is
//! the compiler's to take.
//!
//! The kind is the opcode's (`..F` an `F64` slot, `..W` an `I32` one), so the verifier knows what
//! the register holds on the fall-through edge, and the slot is proved at run time, as a property
//! cache's is: the shape proves it, and C and the shape are written only by the proof. C as the
//! compiler wrote it is its guess (a class whose parent it cannot see does not know where its
//! fields are), which nothing reads before a proof writes it: a verified file's caches are empty.
//!
//!   GetFieldNF / GetFieldNW   [op A B C] [atom] [shape: 2 words]
//!
//! A converting read (docs/language.md, "Inference") of a field as one instruction: R[A] = `+R[B].x`,
//! a double. The guard and the proof are the ones above; on any other receiver the slow path reads
//! the property as `GetProp` would (a getter runs nested, a primitive's prototype is asked, undefined
//! and null raise) and converts it with ToNumber, which may run the program's `valueOf`. So it
//! computes what the read as written and a `ToF64` after it compute, with no miss to jump to.
//!
//!   GetPropN   [op A B C] [atom] [shape: 2 words]
//!
//! The same read of a property no struct holds: one declared `number` (docs/language.md, "Number
//! hints"). The cached shape says which inline slot the property is in (C, written with the shape)
//! and nothing of what it holds, so the hit tests the value: a number is the answer, anything else
//! is the slow path, which reads and converts as above.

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

/// The slot of the field the instruction at `pc` (whose word is `i`) reads or writes in `x`: C when
/// `x` has the shape the instruction caches, else the one the slow path proves (and caches with
/// the shape): a typed layout's field of the instruction's name, of `kind`. `None`: the miss.
#[inline(always)]
unsafe fn guard(pc: *const u32, i: u32, x: Value, kind: Ty) -> Option<usize> {
    unsafe {
        if !x.is_object() {
            return None;
        }
        if (*x.ptr::<Obj>()).shape == cached_shape(pc.add(2)) {
            return Some(c(i));
        }
        prove(pc as *mut u32, x, kind)
    }
}

#[inline(never)]
unsafe fn prove(pc: *mut u32, x: Value, kind: Ty) -> Option<usize> {
    unsafe {
        let o = x.ptr::<Obj>();
        let shape = (*o).shape;
        if (*o).hdr.kind != KIND_OBJECT {
            return None;
        }
        let slot = crate::structs::slot_of(shape, *pc.add(1), kind)?;
        // `no-ic` keeps the proof uncached: every receiver takes this path.
        if !cfg!(feature = "no-ic") {
            *pc = (*pc & 0x00ff_ffff) | (slot as u32) << 24;
            write_shape(pc.add(2), shape);
        }
        Some(slot)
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
    unsafe { prove_slot(pc, x) }
}

/// The inline slot of the own data property the instruction at `pc` names, of an object of `x`'s
/// shape (a plain object's tree shape), which the instruction then caches: C the slot, the shape
/// the guard. The opcode stays what it is.
unsafe fn prove_slot(pc: *mut u32, x: Value) -> Option<usize> {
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
            *pc = (*pc & 0x00ff_ffff) | (slot as u32) << 24;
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

/// `GetFieldF A B C` + field: R[A] = the `F64` field of R[B] (in slot C), or the miss.
#[inline(always)]
pub(super) unsafe fn op_getfieldf(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, b(i));
        let slot = guard(s.pc, i, x, Ty::F64);
        if let Some(slot) = slot {
            set(reg(s, a(i)), *inline_slots(x.ptr::<Object>()).add(slot));
        }
        go(s, slot.is_some())
    }
}

/// `GetFieldW A B C` + field: R[A] = the `I32` field of R[B] (in slot C), or the miss.
#[inline(always)]
pub(super) unsafe fn op_getfieldw(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, b(i));
        let slot = guard(s.pc, i, x, Ty::I32);
        if let Some(slot) = slot {
            set(reg(s, a(i)), *inline_slots(x.ptr::<Object>()).add(slot));
        }
        go(s, slot.is_some())
    }
}

/// The words of a converting field read.
const FIELDN_LEN: usize = len(O::GetFieldNF);
const _: () = assert!(len(O::GetFieldNW) == FIELDN_LEN && len(O::GetPropN) == FIELDN_LEN);

/// `GetFieldNF A B C` + field: R[A] = the `F64` field of R[B] (in slot C), else `+R[B][name]`.
#[inline(always)]
pub(super) unsafe fn op_getfieldnf(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, b(i));
        let v = if let Some(slot) = guard(s.pc, i, x, Ty::F64) {
            *inline_slots(x.ptr::<Object>()).add(slot)
        } else {
            check!(s, read_number(s.vm, s.base, x, *s.pc.add(1)))
        };
        set(reg(s, a(i)), v);
        s.pc = s.pc.add(FIELDN_LEN);
        Ctl::Next
    }
}

/// `GetFieldNW A B C` + field: R[A] = the `I32` field of R[B] (in slot C) as a double, else
/// `+R[B][name]`.
#[inline(always)]
pub(super) unsafe fn op_getfieldnw(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, b(i));
        let v = if let Some(slot) = guard(s.pc, i, x, Ty::I32) {
            Value::number((*inline_slots(x.ptr::<Object>()).add(slot)).as_int() as f64)
        } else {
            check!(s, read_number(s.vm, s.base, x, *s.pc.add(1)))
        };
        set(reg(s, a(i)), v);
        s.pc = s.pc.add(FIELDN_LEN);
        Ctl::Next
    }
}

/// `+x[name]` of the frame at `base`: the property read as `GetProp` reads it, then ToNumber; a
/// double, or `EXCEPTION`. A number in an own data property of a plain object is taken with no
/// lookup past its shape: what a typed field's read meets on an instance that left its layout
/// (docs/language.md, "Typed fields").
#[inline(never)]
unsafe fn read_number(vm: *mut crate::vm::Vm, base: *mut Value, x: Value, atom: u32) -> Value {
    unsafe {
        if x.is_object() && (*x.ptr::<Obj>()).hdr.kind == KIND_OBJECT {
            let shape = &*(*x.ptr::<Obj>()).shape;
            if let Some(slot) = shape.find(atom)
                && slot < shape.inline_cap as usize
                && !shape.is_accessor(slot)
                && let Some(n) = (*inline_slots(x.ptr::<Object>()).add(slot)).to_f64()
            {
                return Value::number(n);
            }
        }
        let js = crate::js::Js::frame(vm, base);
        let v = super::natives::get_atom(js, x, atom);
        if v == Value::EXCEPTION {
            return v;
        }
        let n = crate::string::convert::to_number(js, v);
        crate::object::decref_if_heap(v);
        match n {
            Ok(f) => Value::number(f),
            Err(_) => Value::EXCEPTION,
        }
    }
}

/// `GetPropN A B C` + field: R[A] = `+R[B][name]`, a double: a converting read of a property that
/// is a number by its declaration (docs/language.md, "Number hints"), where no shape says what the
/// slot holds. When R[B] has the cached shape, inline slot C is the property and a number in it is
/// the answer; anything else (another shape, a value that is no number) is the slow path: the read
/// as `GetProp` reads it and ToNumber, which caches the receiver's shape when it proves the slot.
#[inline(always)]
pub(super) unsafe fn op_getpropn(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, b(i));
        let v = if x.is_object() && (*x.ptr::<Obj>()).shape == cached_shape(s.pc.add(2)) {
            *inline_slots(x.ptr::<Object>()).add(c(i))
        } else {
            Value::UNDEFINED
        };
        let v = if v.is_double() {
            v
        } else if v.is_int() {
            Value::double(v.as_int() as f64)
        } else {
            check!(s, prop_number(s.vm, s.base, s.pc as *mut u32, x))
        };
        set(reg(s, a(i)), v);
        s.pc = s.pc.add(FIELDN_LEN);
        Ctl::Next
    }
}

/// `GetPropN`'s slow path: `+x[name]` (`read_number`), after the site caches `x`'s shape when the
/// property is an own data property in an inline slot of a plain object (`prove_slot`). One shape
/// at a time: a site that meets several is looked up at each change.
#[inline(never)]
unsafe fn prop_number(vm: *mut crate::vm::Vm, base: *mut Value, pc: *mut u32, x: Value) -> Value {
    unsafe {
        if x.is_object()
            && let Some(slot) = prove_slot(pc, x)
            && let Some(f) = (*inline_slots(x.ptr::<Object>()).add(slot)).to_f64()
        {
            return Value::double(f);
        }
        read_number(vm, base, x, *pc.add(1))
    }
}

/// `SetFieldF A B C` + field: the `F64` field of R[A] (in slot C) = the double R[B], or the miss.
/// Nothing is released or counted: both are numbers.
#[inline(always)]
pub(super) unsafe fn op_setfieldf(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, a(i));
        let slot = guard(s.pc, i, x, Ty::F64);
        if let Some(slot) = slot {
            *inline_slots(x.ptr::<Object>()).add(slot) = *reg(s, b(i));
        }
        go(s, slot.is_some())
    }
}

/// `SetFieldW A B C` + field: the `I32` field of R[A] (in slot C) = the int32 R[B], or the miss.
#[inline(always)]
pub(super) unsafe fn op_setfieldw(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, a(i));
        let slot = guard(s.pc, i, x, Ty::I32);
        if let Some(slot) = slot {
            *inline_slots(x.ptr::<Object>()).add(slot) = *reg(s, b(i));
        }
        go(s, slot.is_some())
    }
}
