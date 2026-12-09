//! The second level of the property caches: one table for every site that sees more than one
//! shape.
//!
//! A site's own cache holds one shape (`props.rs`). When a receiver of another shape reaches a
//! site that has one, the site becomes `GetPropPoly` / `SetPropPoly` and stays so: these look the
//! (shape, name) pair up in a table the whole runtime shares, direct-mapped, where an entry is
//! one of the answers a site's own cache can hold. A site a base class's method reads `this`
//! through, which sees every subclass's shape, costs a hash and three compares instead of a
//! lookup and a rewrite of the instruction each time the shape changes.
//!
//! An entry's proof is the same as a site's: the shape alone for an own slot (shapes are never
//! freed, so the key cannot come to mean another layout), the prototype epoch as well for what is
//! found or not found up the chain (`shape.rs`). Reads and writes of one pair are different
//! entries (a write must also know the slot is writable, and an add is not a read), kept apart by
//! the hash. A miss takes the generic path, which fills the entry (`props::Site`); what the table
//! has no answer for (an own accessor, which a site of one shape caches, an array's length, a
//! missing property of a name not every kind of receiver lacks) is looked up every time.
//!
//! **Inline entries.** A `GetPropPoly` / `SetPropPoly` site no longer needs the words of its own
//! cache, so they keep the first two shapes the site met whose answer is an own inline data slot
//! (the one its own cache held before, and the next), which the site compares before it asks the
//! table (`inline_slot`):
//!
//! ```text
//! [op A B C] [atom] [shape 1: 2 words] [shape 2: 2 words] [slot 2]      C: slot 1
//! ```
//!
//! An empty entry's shape is 0, which no object's is; word 6's high bits count the shapes the site
//! met past its entries (`keep_inline`). An entry is proved as the table's own-slot answer is, by
//! the shape alone, and is never replaced: a site of more shapes asks the table for the others,
//! which keeps every answer too (compiled code probes it, `codegen::get_prop`), and a site of
//! many more empties both for good. So a site of two shapes, a base class's method that reads
//! `this` of two subclasses, reads with two compares and no hash (x64: 9.5 ns a read before, 8.3
//! now, as a site of one shape), and leaves the table to the sites that need it.

use super::accessors::{enter_accessor, enterable, getter_ret, plain_getter, plain_setter, setter_ret};
use super::props::{GET_LEN, SET_LEN, cached_shape, get_prop_slow, set_prop_slow, write_shape};
use super::{Ctl, St, reg, set};
use crate::object::{Accessor, Obj, Object, incref_if_heap, inline_slots};
use crate::opcode::{a, b, c};
use crate::rt::{self, Shape};
use crate::value::Value;

/// The inline slot of a receiver of `shape` that an inline entry of the poly site at `pc` holds
/// (see the module comment).
#[inline(always)]
pub(crate) unsafe fn inline_slot(pc: *const u32, shape: *const Shape) -> Option<usize> {
    unsafe {
        if cached_shape(pc.add(2)) == shape {
            Some(c(*pc))
        } else if cached_shape(pc.add(4)) == shape {
            Some((*pc.add(6) & 0xff) as usize)
        } else {
            None
        }
    }
}

/// The bits of a poly site's word 6 above its second entry's slot: the shapes the site met past
/// its two entries (`keep_inline`), and that it stopped keeping any (`MEGA`).
const PAST_ONE: u32 = 1 << 8;
const PAST_MASK: u32 = 0xff << 8;
const MEGA: u32 = 1 << 31;
/// The shapes past its entries after which a site keeps none: at a site of many shapes, whether
/// one of two compares answers is no pattern a branch predictor learns, and each miss of it cost
/// more than the compares save (8 shapes at a site: 0.9 ns a read more than the table alone).
const PAST_MAX: u32 = 2;

/// The site at `pc` becomes a poly site (`props::Site::to_poly`): the site's own cache of an own
/// inline slot (`own`: its shape in words 2-3, its slot in C) stays as the first inline entry; any
/// other form's words mean something else, and are emptied.
pub(super) unsafe fn empty_entries(pc: *mut u32, own: bool) {
    unsafe {
        if !own {
            write_shape(pc.add(2), core::ptr::null());
            *pc &= 0x00ff_ffff;
        }
        write_shape(pc.add(4), core::ptr::null());
        *pc.add(6) = 0;
    }
}

/// Keeps `shape`'s own inline slot `slot` (below 256, as every inline slot is) in a free inline
/// entry of the poly site at `pc`, if one is free; else counts a shape past them, and past
/// `PAST_MAX` empties both for good (`MEGA`): the site asks the table alone.
pub(super) unsafe fn keep_inline(pc: *mut u32, shape: *const Shape, slot: usize) {
    unsafe {
        let w = *pc.add(6);
        if w & MEGA != 0 || slot >= 256 || inline_slot(pc, shape).is_some() {
            return;
        }
        if cached_shape(pc.add(2)).is_null() {
            write_shape(pc.add(2), shape);
            *pc = (*pc & 0x00ff_ffff) | (slot as u32) << 24;
        } else if cached_shape(pc.add(4)).is_null() {
            write_shape(pc.add(4), shape);
            *pc.add(6) = (w & PAST_MASK) | slot as u32;
        } else if (w & PAST_MASK) / PAST_ONE < PAST_MAX {
            *pc.add(6) = w + PAST_ONE;
        } else {
            write_shape(pc.add(2), core::ptr::null());
            *pc &= 0x00ff_ffff;
            write_shape(pc.add(4), core::ptr::null());
            *pc.add(6) = MEGA;
        }
    }
}

/// What an entry proves, in the low bits of its payload (the rest: a slot index, or an address
/// with those bits clear).
pub(super) const GET_INLINE: usize = 0;
pub(super) const GET_EXTRA: usize = 1;
/// The address of a data slot up the chain.
pub(super) const GET_CHAIN: usize = 2;
/// The address of the slot of an accessor pair up the chain.
pub(super) const GET_GETTER: usize = 3;
pub(super) const SET_INLINE: usize = 4;
pub(super) const SET_EXTRA: usize = 5;
/// The shape after the add (the receiver's shape is its parent; the slot is the next one).
pub(super) const SET_ADD: usize = 6;
pub(super) const SET_SETTER: usize = 7;
const KIND: usize = 7;

#[derive(Clone, Copy)]
struct Entry {
    shape: *const Shape,
    payload: usize,
    atom: u32,
    /// The prototype epoch the entry was proved under; unused by the own-slot kinds.
    epoch: u32,
}

const SIZE: usize = 2048;
static mut TABLE: [Entry; SIZE] = [Entry { shape: core::ptr::null(), payload: 0, atom: 0, epoch: 0 }; SIZE];

/// The table as compiled code reads it (`interp/jit`): where it is, an entry's size and fields,
/// the mask of its index, and the multiplier of the name in `entry`'s hash.
#[cfg(feature = "jit")]
pub(crate) mod raw {
    use super::{Entry, SIZE, TABLE};
    use core::mem::{offset_of, size_of};
    pub(crate) const ENTRY: usize = size_of::<Entry>();
    pub(crate) const SHAPE: usize = offset_of!(Entry, shape);
    pub(crate) const PAYLOAD: usize = offset_of!(Entry, payload);
    pub(crate) const ATOM: usize = offset_of!(Entry, atom);
    pub(crate) const EPOCH: usize = offset_of!(Entry, epoch);
    pub(crate) const MASK: usize = SIZE - 1;
    pub(crate) const NAME_MUL: usize = 0x9E37_79B1;
    pub(crate) fn table() -> *const u8 {
        &raw const TABLE as *const u8
    }
}

/// Empties the cache: shapes were freed (`shape::free_dead_roots`), and an entry is found by
/// its shape's address.
pub(crate) fn clear() {
    unsafe {
        for e in (*(&raw mut TABLE)).iter_mut() {
            *e = Entry { shape: core::ptr::null(), payload: 0, atom: 0, epoch: 0 };
        }
    }
}

/// The entry of (shape, atom) for a read, or (`set`) for a write: the neighbouring one.
#[inline(always)]
unsafe fn entry(shape: *const Shape, atom: u32, set: bool) -> *mut Entry {
    // A shape is a boxed struct: its low bits say nothing.
    // Compiled code computes the same for a read (`raw`, `codegen::get_prop_poly`).
    let h = (shape as usize >> 4) ^ (atom as usize).wrapping_mul(0x9E37_79B1) ^ set as usize;
    unsafe { (&raw mut TABLE as *mut Entry).add(h & (SIZE - 1)) }
}

/// Records what the generic path proved for (shape, atom): `kind`, with a slot index or an
/// address, under `epoch` (0 for the kinds that need none).
pub(super) unsafe fn fill(shape: *const Shape, atom: u32, kind: usize, value: usize, epoch: u32) {
    unsafe {
        // A dictionary shape proves nothing (`shape.rs`, "Dictionary shapes").
        if (*shape).dict {
            return;
        }
        let payload = if kind == GET_INLINE || kind == GET_EXTRA || kind == SET_INLINE || kind == SET_EXTRA {
            value << 3 | kind
        } else {
            debug_assert!(value & KIND == 0);
            value | kind
        };
        *entry(shape, atom, kind >= SET_INLINE) = Entry { shape, payload, atom, epoch };
    }
}

/// The slot of an own data property of (shape, atom) the table knows, for a read or (`set`) a
/// write: what a private name's site that has seen several shapes asks (`private.rs`), and a
/// declared field's whose cache missed (`fields.rs`).
#[inline(always)]
pub(super) unsafe fn own_slot(shape: *const Shape, atom: u32, set: bool) -> Option<usize> {
    unsafe {
        let e = *entry(shape, atom, set);
        if e.shape != shape || e.atom != atom {
            return None;
        }
        let cap = (*shape).inline_cap as usize;
        match e.payload & KIND {
            GET_INLINE | SET_INLINE => Some(e.payload >> 3),
            GET_EXTRA | SET_EXTRA => Some(cap + (e.payload >> 3)),
            _ => None,
        }
    }
}

/// What the table proves of a read of (shape, atom), for a guard of inlined code (`guards.rs`).
pub(super) enum Answer {
    /// An accessor up the chain, its pair at this address.
    Getter(*mut Value),
    /// A data property (own, or up the chain), or nothing on the chain: no getter is called.
    Data,
}

/// The table's answer for a read of (shape, atom), while it holds (its epoch, for what it found
/// up the chain): `None` for none.
pub(super) unsafe fn read_answer(shape: *const Shape, atom: u32) -> Option<Answer> {
    unsafe {
        let e = *entry(shape, atom, false);
        if e.shape != shape || e.atom != atom {
            return None;
        }
        let fresh = e.epoch == (*rt::rt()).proto_epoch;
        match e.payload & KIND {
            GET_INLINE | GET_EXTRA => Some(Answer::Data),
            GET_CHAIN if fresh => Some(Answer::Data),
            GET_GETTER if fresh => Some(Answer::Getter((e.payload & !KIND) as *mut Value)),
            _ => None,
        }
    }
}

/// The answers of `op_getproppoly`, for compiled code (`jit.rs`): a slot's value (owned; a plain
/// getter's too, `accessors::plain_getter`), or the getter to enter (borrowed: the accessor pair
/// holds it), which compiled code enters as a call.
#[cfg(feature = "jit")]
pub(super) unsafe fn get_slot(pc: *const u32, x: Value) -> Option<Result<Value, Value>> {
    unsafe {
        let shape = (*x.ptr::<Obj>()).shape;
        if let Some(slot) = inline_slot(pc, shape) {
            let v = *inline_slots(x.ptr::<Object>()).add(slot);
            incref_if_heap(v);
            return Some(Ok(v));
        }
        let atom = *pc.add(1);
        let e = *entry(shape, atom, false);
        if e.shape != shape || e.atom != atom {
            return None;
        }
        let fresh = e.epoch == (*rt::rt()).proto_epoch;
        let v = match e.payload & KIND {
            GET_INLINE => *inline_slots(x.ptr::<Object>()).add(e.payload >> 3),
            GET_EXTRA => *(*x.ptr::<Object>()).extra.add(e.payload >> 3),
            GET_CHAIN if fresh => *((e.payload & !KIND) as *const Value),
            GET_GETTER if fresh => {
                let get = (*(*((e.payload & !KIND) as *const Value)).ptr::<Accessor>()).get;
                if !enterable(get, 0) {
                    return None;
                }
                match plain_getter(get, x) {
                    Some(v) => v,
                    None => return Some(Err(get)),
                }
            }
            _ => return None,
        };
        incref_if_heap(v);
        Some(Ok(v))
    }
}

/// The answers of `op_setproppoly`, for compiled code (`jit.rs`): the write done (a plain
/// setter's too, `accessors::plain_setter`), or the setter to enter (borrowed), which compiled
/// code enters as a call.
#[cfg(feature = "jit")]
pub(super) unsafe fn set_slot(pc: *const u32, x: Value, v: Value) -> Option<Result<(), Value>> {
    unsafe {
        let o = x.ptr::<Object>();
        let shape = (*o).obj.shape;
        if let Some(slot) = inline_slot(pc, shape) {
            incref_if_heap(v);
            set(inline_slots(o).add(slot), v);
            return Some(Ok(()));
        }
        let atom = *pc.add(1);
        let e = *entry(shape, atom, true);
        if e.shape != shape || e.atom != atom {
            return None;
        }
        let fresh = e.epoch == (*rt::rt()).proto_epoch;
        match e.payload & KIND {
            SET_INLINE => {
                incref_if_heap(v);
                set(inline_slots(o).add(e.payload >> 3), v);
            }
            SET_EXTRA => {
                incref_if_heap(v);
                set((*o).extra.add(e.payload >> 3), v);
            }
            SET_ADD if fresh => {
                incref_if_heap(v);
                *inline_slots(o).add((*shape).keys.len()) = v;
                (*o).obj.shape = (e.payload & !KIND) as *const Shape;
            }
            SET_SETTER if fresh => {
                let setter = (*(*((e.payload & !KIND) as *const Value)).ptr::<Accessor>()).set;
                if !enterable(setter, 1) {
                    return None;
                }
                if !plain_setter(setter, x, v) {
                    return Some(Err(setter));
                }
            }
            _ => return None,
        }
        Some(Ok(()))
    }
}

/// `GetProp` at a site that sees several shapes.
#[inline(always)]
pub(super) unsafe fn op_getproppoly(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, b(i));
        if x.is_object() {
            let shape = (*x.ptr::<Obj>()).shape;
            if let Some(slot) = inline_slot(s.pc, shape) {
                let v = *inline_slots(x.ptr::<Object>()).add(slot);
                incref_if_heap(v);
                set(reg(s, a(i)), v);
                s.pc = s.pc.add(GET_LEN);
                return Ctl::Next;
            }
            let atom = *s.pc.add(1);
            let e = *entry(shape, atom, false);
            if e.shape == shape && e.atom == atom {
                let fresh = e.epoch == (*rt::rt()).proto_epoch;
                let v = match e.payload & KIND {
                    GET_INLINE => Some(*inline_slots(x.ptr::<Object>()).add(e.payload >> 3)),
                    GET_EXTRA => Some(*(*x.ptr::<Object>()).extra.add(e.payload >> 3)),
                    GET_CHAIN if fresh => Some(*((e.payload & !KIND) as *const Value)),
                    GET_GETTER if fresh => {
                        let get = (*(*((e.payload & !KIND) as *const Value)).ptr::<Accessor>()).get;
                        if enterable(get, 0) {
                            match plain_getter(get, x) {
                                Some(v) => Some(v),
                                None => return enter_accessor(s, get, x, None, getter_ret()),
                            }
                        } else {
                            None
                        }
                    }
                    _ => None,
                };
                if let Some(v) = v {
                    incref_if_heap(v);
                    set(reg(s, a(i)), v);
                    s.pc = s.pc.add(GET_LEN);
                    return Ctl::Next;
                }
            }
        }
        let v = check!(s, get_prop_slow(s.vm, s.base, s.pc as *mut u32, x));
        set(reg(s, a(i)), v);
        s.pc = s.pc.add(GET_LEN);
        Ctl::Next
    }
}

/// `SetProp` at a site that sees several shapes.
#[inline(always)]
pub(super) unsafe fn op_setproppoly(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, a(i));
        let v = *reg(s, b(i));
        if x.is_object() {
            let o = x.ptr::<Object>();
            let shape = (*o).obj.shape;
            if let Some(slot) = inline_slot(s.pc, shape) {
                incref_if_heap(v);
                set(inline_slots(o).add(slot), v);
                s.pc = s.pc.add(SET_LEN);
                return Ctl::Next;
            }
            let atom = *s.pc.add(1);
            let e = *entry(shape, atom, true);
            if e.shape == shape && e.atom == atom {
                let fresh = e.epoch == (*rt::rt()).proto_epoch;
                let done = match e.payload & KIND {
                    SET_INLINE => {
                        incref_if_heap(v);
                        set(inline_slots(o).add(e.payload >> 3), v);
                        true
                    }
                    SET_EXTRA => {
                        incref_if_heap(v);
                        set((*o).extra.add(e.payload >> 3), v);
                        true
                    }
                    // The slot is free, so nothing is released (`SetPropAdd`).
                    SET_ADD if fresh => {
                        incref_if_heap(v);
                        *inline_slots(o).add((*shape).keys.len()) = v;
                        (*o).obj.shape = (e.payload & !KIND) as *const Shape;
                        true
                    }
                    SET_SETTER if fresh => {
                        let setter = (*(*((e.payload & !KIND) as *const Value)).ptr::<Accessor>()).set;
                        if enterable(setter, 1) {
                            if plain_setter(setter, x, v) {
                                s.pc = s.pc.add(SET_LEN);
                                return Ctl::Next;
                            }
                            return enter_accessor(s, setter, x, Some(v), setter_ret());
                        }
                        false
                    }
                    _ => false,
                };
                if done {
                    s.pc = s.pc.add(SET_LEN);
                    return Ctl::Next;
                }
            }
        }
        check!(s, set_prop_slow(s.vm, s.base, s.pc as *mut u32, x, v));
        s.pc = s.pc.add(SET_LEN);
        Ctl::Next
    }
}
