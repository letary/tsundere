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
//! A receiver that is an ordinary object (a plain literal, JSON's, one that left its layout) whose
//! property is an own data property in an inline slot holding a number turns the site into a
//! `GetPropN` in place, its cache that shape (`quicken`): what such a site meets again is then a
//! hit, where the guard would miss every time. `GetPropN` reads a typed layout's slot too (a
//! number in it), so nothing the site computes changes; its cache words are the same, and every
//! reader of a converting read's cache tests the slot's value once the site may have changed
//! (crates/jit: a lone `GetFieldNF` is compiled as `GetPropN` is; its step runs the handler of
//! the opcode the site has now, `interp/jit`).
//!
//!   GetPropN   [op A B C] [atom] [shape: 2 words]
//!
//! The same read of a property no struct holds: one declared `number` (docs/language.md, "Number
//! hints"). The cached shape says which slot the property is in (C, written with the shape: below
//! `NUM_EXTRA` an inline slot, else slot `C - NUM_EXTRA` of the overflow array, where an object JSON
//! made keeps its properties) and nothing of what it holds, so the hit tests the value: a number is
//! the answer, anything else is the slow path, which reads and converts as above.
//!
//!   GetFieldD / SetFieldD   [op A B C] [atom] [shape: 2 words]
//!
//! A read (R[A] = R[B].name) or a write (R[A].name = R[B]) of a field a class declares, of any
//! kind (an object's, a string's, a number hinted or typed), on a receiver the compiler predicted
//! an instance of the class (docs/language.md, "Declared fields"). To the interpreter it is the
//! cached property read or write of one shape: when the receiver has the cached shape, slot C is
//! an own data property of that name in an inline slot (a write's also writable, and of no number
//! kind: a typed slot's write converts, which the slow path does), read or written as
//! `GetPropOwn` / `SetPropOwn` do, a typed slot's number being the value it holds. On any other
//! receiver the slow path is the property's generic read or write, exactly `GetProp`'s /
//! `SetProp`'s (a getter or a setter runs nested, a proxy's trap, a primitive's prototype, the
//! TypeError of undefined and null), and when the receiver is a plain object whose shape has the
//! field in such a slot it caches that shape with the slot in C (`structs::data_slot`), when its
//! cache is empty; the shared cache of `poly.rs` answers it for each other shape, so a site that
//! alternates between shapes keeps its first one and rewrites nothing. No miss: what the
//! declaration claims is compiled code's to rely on (crates/jit: a field group's proof, and
//! compiled code leaves to this handler where it fails); here it only names the cache.

use super::props::{cached_shape, write_shape};
use super::{Ctl, St, reg, set};
use crate::object::{Array, Header, KIND_OBJECT, Obj, Object, incref_if_heap, inline_slots, is_holeless_array};
use crate::opcode::{Op as O, a, b, c, len, sc};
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
        let off = if hit {
            0
        } else {
            // The first miss marks the instruction (`opcode::MISSED`), for the JIT.
            let at = s.pc.add(FIELD_MISS) as *mut u32;
            let w = *at;
            if w & crate::opcode::MISSED == 0 && !cfg!(feature = "no-ic") {
                *at = w | crate::opcode::MISSED;
            }
            crate::opcode::miss_offset(w)
        };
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

/// `GetPropN`'s C at and past this: a slot of the overflow array (`num_slot`).
pub const NUM_EXTRA: usize = 0x80;

/// `GetPropN`'s C for the own data property `atom` of an object of `shape` (a plain object's tree
/// shape): its inline slot, or `NUM_EXTRA` and its index in the overflow array; `None` past what C
/// holds, or for an accessor.
unsafe fn num_slot(shape: *const crate::shape::Shape, atom: u32) -> Option<usize> {
    unsafe {
        if (*shape).dict {
            return None;
        }
        let slot = (*shape).find(atom)?;
        if (*shape).is_accessor(slot) {
            return None;
        }
        let cap = (*shape).inline_cap as usize;
        if slot < cap {
            (slot < NUM_EXTRA).then_some(slot)
        } else {
            (slot - cap < NUM_EXTRA).then_some(NUM_EXTRA | (slot - cap))
        }
    }
}

/// The value in `GetPropN`'s slot C of the object `x` (`num_slot`).
#[inline(always)]
unsafe fn num_at(x: Value, c: usize) -> Value {
    unsafe {
        if c < NUM_EXTRA { *inline_slots(x.ptr::<Object>()).add(c) } else { *(*x.ptr::<Object>()).extra.add(c - NUM_EXTRA) }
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
            check!(s, quicken(s.vm, s.base, s.pc as *mut u32, x))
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
            check!(s, quicken(s.vm, s.base, s.pc as *mut u32, x))
        };
        set(reg(s, a(i)), v);
        s.pc = s.pc.add(FIELDN_LEN);
        Ctl::Next
    }
}

/// The slow path of `GetFieldNF` / `GetFieldNW` (the receiver is no typed layout with the field
/// of the instruction's kind): when `x` is an ordinary object whose property is an own data
/// property in an inline slot holding a number, the site becomes `GetPropN` with `x`'s shape and
/// that slot cached (see the module comment) and the number is the answer; else `+x[name]`.
#[inline(never)]
unsafe fn quicken(vm: *mut crate::vm::Vm, base: *mut Value, pc: *mut u32, x: Value) -> Value {
    unsafe {
        if !cfg!(feature = "no-ic") && x.is_object() && (*x.ptr::<Obj>()).hdr.kind == KIND_OBJECT {
            let shape = (*x.ptr::<Obj>()).shape;
            if let Some(c) = num_slot(shape, *pc.add(1))
                && let Some(n) = num_at(x, c).to_f64()
            {
                write_shape(pc.add(2), shape);
                *pc = (*pc & 0x00ff_ff00) | (c as u32) << 24 | O::GetPropN as u32;
                return Value::double(n);
            }
        }
        read_number(vm, base, x, *pc.add(1))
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
            num_at(x, c(i))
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
/// property is an own data property of a plain object in a slot C can name (`num_slot`). One
/// shape at a time: a site that meets several is looked up at each change.
#[inline(never)]
unsafe fn prop_number(vm: *mut crate::vm::Vm, base: *mut Value, pc: *mut u32, x: Value) -> Value {
    unsafe {
        if x.is_object() && (*x.ptr::<Obj>()).hdr.kind == KIND_OBJECT {
            let shape = (*x.ptr::<Obj>()).shape;
            if let Some(c) = num_slot(shape, *pc.add(1)) {
                if !cfg!(feature = "no-ic") {
                    *pc = (*pc & 0x00ff_ffff) | (c as u32) << 24;
                    write_shape(pc.add(2), shape);
                }
                if let Some(f) = num_at(x, c).to_f64() {
                    return Value::double(f);
                }
            }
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

/// The kinds of an element's field read (`GetElemFN`), in its last word above the slot (its low
/// byte, the one the cache was proved for, as `GetPropN`'s C: below `NUM_EXTRA` an inline slot,
/// else one of the overflow array): an `F64` field (0), an `I32` one (`ELEM_FIELD_I32`), a
/// property declared `number` (`ELEM_FIELD_PROP`: `GetPropN`'s read, which no layout proves). A
/// typed field's read that meets an ordinary object with a number in the property becomes the
/// last kind in place, as `GetFieldNF` becomes `GetPropN` (`quicken`).
pub const ELEM_FIELD_I32: u32 = 1 << 8;
pub const ELEM_FIELD_PROP: u32 = 1 << 9;

/// The words of an element's field read.
const ELEMN_LEN: usize = len(O::GetElemFN);
const _: () = assert!(len(O::GetElemFNI) == ELEMN_LEN);

/// `GetElemFN A B C` + field: R[A] = `+R[B][R[C]].name`, a double: `GetElem` and then
/// `GetFieldNF`, `GetFieldNW` or `GetPropN` (the kind) in one instruction, the element in no
/// register.
#[inline(always)]
pub(super) unsafe fn op_getelemfn(s: &mut St, i: u32) -> Ctl {
    unsafe { elem_field(s, i, *reg(s, c(i))) }
}

/// `GetElemFNI A B C` + field: the same with C the index itself (`a[0].x`).
#[inline(always)]
pub(super) unsafe fn op_getelemfni(s: &mut St, i: u32) -> Ctl {
    unsafe { elem_field(s, i, Value::int(sc(i))) }
}

/// `GetElemFN`'s body: when R[B] is an array without holes, the index an int32 inside it, the
/// element an object of the cached shape and the slot a number (a typed field's always is), that
/// number as a double; anything else `elem_field_slow`, which reads the element and then its
/// field as the two instructions would. The hit is the same for every kind.
#[inline(always)]
unsafe fn elem_field(s: &mut St, i: u32, ix: Value) -> Ctl {
    unsafe {
        let x = *reg(s, b(i));
        let mut v = Value::UNDEFINED;
        if x.is_object() && ix.is_int() && is_holeless_array(x.ptr::<Header>()) {
            let arr = x.ptr::<Array>();
            let n = ix.as_int() as u32;
            if n < (*arr).len {
                let e = *(*arr).elems.add(n as usize);
                if e.is_object() && (*e.ptr::<Obj>()).shape == cached_shape(s.pc.add(2)) {
                    v = num_at(e, *s.pc.add(4) as u8 as usize);
                }
            }
        }
        let v = if v.is_double() {
            v
        } else if v.is_int() {
            Value::double(v.as_int() as f64)
        } else {
            check!(s, elem_field_slow(s.vm, s.base, s.pc as *mut u32, x, ix))
        };
        set(reg(s, a(i)), v);
        s.pc = s.pc.add(ELEMN_LEN);
        Ctl::Next
    }
}

/// `+x[ix].name` of the frame at `base`, for the instruction at `pc`: the element read as `GetElem`
/// reads it, then its field as `GetFieldNF` / `GetFieldNW` / `GetPropN` read it (the slot proved
/// and cached with the element's shape, else the property read and converted). A double, or
/// `EXCEPTION`. The element is held through the read: a getter or a conversion that takes it
/// out of the array does not free it.
#[inline(never)]
pub(crate) unsafe fn elem_field_slow(vm: *mut crate::vm::Vm, base: *mut Value, pc: *mut u32, x: Value, ix: Value) -> Value {
    unsafe {
        let e = super::elems::get_elem_op(vm, base, x, ix);
        if e == Value::EXCEPTION {
            return e;
        }
        let slot = if !e.is_object() {
            None
        } else if (*e.ptr::<Obj>()).shape == cached_shape(pc.add(2)) {
            Some(*pc.add(4) as u8 as usize)
        } else {
            prove_elem(pc, e)
        };
        let v = match slot.and_then(|slot| num_at(e, slot).to_f64()) {
            Some(f) => Value::double(f),
            None => read_number(vm, base, e, *pc.add(1)),
        };
        crate::object::decref_if_heap(e);
        v
    }
}

/// The slot of an element's field read's field in `e`'s shape (as `GetPropN`'s C names one),
/// which the instruction then caches (the slot in its last word's low byte, the shape the
/// guard): a typed layout's field of the kind (`prove`'s), or for a property declared `number` an
/// own data property of a plain object (`num_slot`). A typed field's read whose element is an
/// ordinary object with a number in the property becomes a `number` property's read, that shape
/// cached (`quicken`'s rule): a site that meets such objects then hits.
unsafe fn prove_elem(pc: *mut u32, e: Value) -> Option<usize> {
    unsafe {
        let o = e.ptr::<Obj>();
        let shape = (*o).shape;
        if (*o).hdr.kind != KIND_OBJECT {
            return None;
        }
        let (atom, w) = (*pc.add(1), *pc.add(4));
        let mut kind = w & !0xff;
        let slot = if kind == ELEM_FIELD_PROP {
            num_slot(shape, atom)?
        } else if let Some(slot) = crate::structs::slot_of(shape, atom, if kind == ELEM_FIELD_I32 { Ty::I32 } else { Ty::F64 }) {
            // A layout's slot past what the word names: the read as written, uncached.
            if slot >= NUM_EXTRA {
                return None;
            }
            slot
        } else {
            let c = num_slot(shape, atom)?;
            num_at(e, c).to_f64()?;
            kind = ELEM_FIELD_PROP;
            c
        };
        if !cfg!(feature = "no-ic") {
            *pc.add(4) = kind | slot as u32;
            write_shape(pc.add(2), shape);
        }
        Some(slot)
    }
}

/// The words of a declared field's read or write.
const DECL_LEN: usize = len(O::GetFieldD);
const _: () = assert!(len(O::SetFieldD) == DECL_LEN);

/// `GetFieldD A B C` + field: R[A] = R[B].name, the data property in inline slot C when R[B] has
/// the cached shape (as `GetPropOwn` reads it), else the generic read (`decl_read`).
#[inline(always)]
pub(super) unsafe fn op_getfieldd(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, b(i));
        let v = if x.is_object() && (*x.ptr::<Obj>()).shape == cached_shape(s.pc.add(2)) {
            let v = *inline_slots(x.ptr::<Object>()).add(c(i));
            incref_if_heap(v);
            v
        } else if let Some(slot) = shared_slot(s.pc, x, false) {
            let v = *inline_slots(x.ptr::<Object>()).add(slot);
            incref_if_heap(v);
            v
        } else {
            check!(s, decl_read(s.vm, s.base, s.pc as *mut u32, x))
        };
        set(reg(s, a(i)), v);
        s.pc = s.pc.add(DECL_LEN);
        Ctl::Next
    }
}

/// `SetFieldD A B C` + field: R[A].name = R[B], into inline slot C when R[A] has the cached shape
/// (as `SetPropOwn` writes it), else the generic write (`decl_write`).
#[inline(always)]
pub(super) unsafe fn op_setfieldd(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, a(i));
        let v = *reg(s, b(i));
        if x.is_object() && (*x.ptr::<Obj>()).shape == cached_shape(s.pc.add(2)) {
            incref_if_heap(v);
            set(inline_slots(x.ptr::<Object>()).add(c(i)), v);
        } else if let Some(slot) = shared_slot(s.pc, x, true) {
            incref_if_heap(v);
            set(inline_slots(x.ptr::<Object>()).add(slot), v);
        } else {
            check!(s, decl_write(s.vm, s.base, s.pc as *mut u32, x, v));
        }
        s.pc = s.pc.add(DECL_LEN);
        Ctl::Next
    }
}

/// The inline slot of the field the declared field instruction at `pc` names in `x`, a plain object
/// of another shape than the one the site caches, when the shared cache knows it (`poly.rs`, asked
/// as `GetPropPoly` asks it: a site that alternates between a few shapes, a base class's field
/// read off its subclasses, finds the others there without a call). A site whose cache is empty
/// goes to the slow path, which caches its first shape (`decl_slot`).
#[inline(always)]
unsafe fn shared_slot(pc: *const u32, x: Value, write: bool) -> Option<usize> {
    unsafe {
        if !x.is_object() || (*x.ptr::<Obj>()).hdr.kind != KIND_OBJECT || cached_shape(pc.add(2)).is_null() {
            return None;
        }
        let shape = (*x.ptr::<Obj>()).shape;
        super::poly::own_slot(shape, *pc.add(1), write).filter(|s| *s < (*shape).inline_cap as usize)
    }
}

/// The inline slot of the field the declared field instruction at `pc` names in a plain object of
/// `shape` (`structs::data_slot`; for a write `structs::store_slot`), asked of the shared cache
/// first (`poly.rs`: a site that alternates between a few shapes, a base class's field read off
/// its subclasses, finds each there), else found and put there; the instruction caches it with the
/// slot in C when its own cache is empty. `None`: no such slot, which the generic path serves.
#[inline(always)]
unsafe fn decl_slot(pc: *mut u32, shape: *const crate::rt::Shape, write: bool) -> Option<usize> {
    unsafe {
        let atom = *pc.add(1);
        // `no-ic` keeps every site uncached, the shared cache too: every receiver takes the slow
        // path, which looks the field up.
        if cfg!(feature = "no-ic") {
            return if write { crate::structs::store_slot(shape, atom) } else { crate::structs::data_slot(shape, atom) };
        }
        // An entry the table keeps for a write is one of a plain writable data slot; a typed slot's
        // is never filled (`structs.rs`), so it is one of no number kind.
        let slot = match super::poly::own_slot(shape, atom, write).filter(|s| *s < ((*shape).inline_cap as usize).min(256)) {
            Some(slot) => slot,
            None => {
                let slot = if write { crate::structs::store_slot(shape, atom) } else { crate::structs::data_slot(shape, atom) }?;
                let kind = if write { super::poly::SET_INLINE } else { super::poly::GET_INLINE };
                super::poly::fill(shape, atom, kind, slot, 0);
                slot
            }
        };
        // A site caches the first shape it meets (its cache empty: a site of another function, or
        // this one before, may have put the entry in the table) and keeps it: a site that
        // alternates between shapes rewrites nothing, and finds the others in the table.
        if cached_shape(pc.add(2)).is_null() {
            *pc = (*pc & 0x00ff_ffff) | (slot as u32) << 24;
            write_shape(pc.add(2), shape);
        }
        Some(slot)
    }
}

/// `GetFieldD`'s slow path: `x.name` of the frame at `base` as `GetProp` reads it (owned, or
/// `EXCEPTION`), with the site cached when `x` is a plain object whose own data property it is, in
/// an inline slot (`decl_slot`).
#[inline(never)]
pub(crate) unsafe fn decl_read(vm: *mut crate::vm::Vm, base: *mut Value, pc: *mut u32, x: Value) -> Value {
    unsafe {
        let atom = *pc.add(1);
        if !x.is_object() {
            return super::named::get_primitive(crate::js::Js::frame(vm, base), x, atom);
        }
        let o = x.ptr::<Obj>();
        if (*o).hdr.kind == KIND_OBJECT
            && let Some(slot) = decl_slot(pc, (*o).shape, false)
        {
            let v = *inline_slots(o as *mut Object).add(slot);
            incref_if_heap(v);
            return v;
        }
        super::named::get_named(crate::js::Js::frame(vm, base), o, atom, x)
    }
}

/// `SetFieldD`'s slow path: `x.name = v` (both borrowed) as `SetProp` writes it (`UNDEFINED`, or
/// `EXCEPTION`: a typed slot's value converted, a setter called, a read-only property's or a
/// primitive's TypeError, an add), with the site cached when `x` is a plain object whose own
/// writable data property of no number kind it is, in an inline slot (`decl_slot`).
#[inline(never)]
pub(crate) unsafe fn decl_write(vm: *mut crate::vm::Vm, base: *mut Value, pc: *mut u32, x: Value, v: Value) -> Value {
    unsafe {
        let atom = *pc.add(1);
        if !x.is_object() || (*x.ptr::<Obj>()).hdr.kind != KIND_OBJECT {
            return super::named::set_other(crate::js::Js::frame(vm, base), x, atom, v);
        }
        let o = x.ptr::<Obj>();
        if let Some(slot) = decl_slot(pc, (*o).shape, true) {
            incref_if_heap(v);
            set(inline_slots(o as *mut Object).add(slot), v);
            return Value::UNDEFINED;
        }
        super::named::set_named(crate::js::Js::frame(vm, base), o, atom, v)
    }
}
