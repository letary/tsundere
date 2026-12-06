//! `s.charCodeAt(i)` as one instruction (docs/bytecode.md, "String calls").
//!
//!   StrCodeAt A   [done]
//!
//! A is the window of the call as written, with the receiver already in R[A+3] and the one
//! argument in R[A+4]; the last word is the offset of the code after the call, from the next
//! instruction. The call as written follows: the method read off the receiver and called with the
//! window. When the receiver is a string, `String.prototype.charCodeAt` is still the function the
//! realm put there, and the argument is a number that names a unit of the string, R[A] is that
//! unit (an int32) and the instruction jumps over the call. Anything else falls into the call as
//! written: another receiver, a method replaced, an index past the end (NaN), an argument to
//! convert. So the program runs what its text says.
//!
//! A string has no property of its own but its units and `length`, so the method a read finds is
//! the prototype's: the proof is the prototype's slot, read when the instruction runs (`Table`). It
//! runs no code of the program and raises nothing.
//!
//! One difference from the text, as `MathF`'s: the method is looked at after the argument is
//! evaluated, where the text reads it before. Only an argument that replaces the method while it
//! is evaluated, or a receiver that is no string and whose read of `charCodeAt` runs code, can
//! tell.

use super::{Ctl, St, reg, set};
use crate::object::{Obj, decref_if_heap, incref_if_heap};
use crate::opcode::a;
use crate::rt::Shape;
use crate::string::Str;
use crate::value::Value;

/// What `StrCodeAt` proves a call against: the function the realm put at
/// `String.prototype.charCodeAt` (a count held, so no other function can take its place in
/// memory; a hole's bits for none), and where the prototype holds the property under the shape it
/// had when last looked at (null: not as a plain data property).
pub(crate) struct Table {
    expected: Value,
    shape: *const Shape,
    slot: *const Value,
}

/// The bits no slot holds: `Table::expected` of a realm without the method.
const NONE: Value = Value::EXCEPTION;

impl Table {
    pub(crate) const EMPTY: Table = Table { expected: NONE, shape: core::ptr::null(), slot: core::ptr::null() };

    /// The table of `proto`, the `String.prototype` the realm just made (null: none).
    pub(crate) unsafe fn of(proto: *mut Obj) -> Table {
        unsafe {
            let mut t = Table::EMPTY;
            if proto.is_null() {
                return t;
            }
            t.find(proto);
            if !t.slot.is_null() && (*t.slot).is_object() {
                t.expected = *t.slot;
                incref_if_heap(t.expected);
            }
            t
        }
    }

    /// Gives the function's count back (`State::release_globals`).
    pub(crate) unsafe fn release(&mut self) {
        unsafe {
            let t = core::mem::replace(self, Table::EMPTY);
            if t.expected != NONE {
                decref_if_heap(t.expected);
            }
        }
    }

    /// Where `proto` holds `charCodeAt` under its present shape. A dictionary's shape says
    /// nothing of what the object holds, nor does an accessor's slot: null.
    #[cold]
    #[inline(never)]
    unsafe fn find(&mut self, proto: *mut Obj) {
        unsafe {
            let shape = (*proto).shape;
            self.shape = shape;
            self.slot = core::ptr::null();
            if (*shape).dict {
                return;
            }
            if let Some(slot) = (*shape).find(crate::build::intern("charCodeAt"))
                && !(*shape).is_accessor(slot)
            {
                self.slot = crate::property::slot_ptr(proto, slot);
            }
        }
    }
}

/// The unit `ix` names in `x`, when `x` is a string whose `charCodeAt` is the realm's and `ix` a
/// number that names one (see the module comment).
#[inline(always)]
pub(crate) unsafe fn code_at(x: Value, ix: Value) -> Option<i32> {
    unsafe {
        if !x.is_string() {
            return None;
        }
        let t = &mut (*crate::realm::state()).strcode;
        if t.expected == NONE {
            return None;
        }
        let proto = crate::realm::string_prototype();
        if proto.is_null() {
            return None;
        }
        if (*proto).shape != t.shape {
            t.find(proto);
        }
        if t.slot.is_null() || *t.slot != t.expected {
            return None;
        }
        // The position as the builtin takes it: truncated, NaN as 0.
        let n = if ix.is_int() {
            ix.as_int() as u32
        } else {
            let d = ix.to_f64()?;
            let d = if d.is_nan() { 0.0 } else { d.trunc() };
            if !(0.0..4294967296.0).contains(&d) {
                return None;
            }
            d as u32
        };
        crate::string::unit_at(x.ptr::<Str>(), n).map(|u| u as i32)
    }
}

/// The words of `StrCodeAt`: the instruction and its jump.
const LEN: usize = crate::opcode::len(crate::opcode::Op::StrCodeAt);

/// `StrCodeAt A` + jump: R[A] = the unit and the jump, or the next instruction.
#[inline(always)]
pub(super) unsafe fn op_strcodeat(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let w = reg(s, a(i));
        let off = match code_at(*w.add(3), *w.add(4)) {
            Some(u) => {
                set(w, Value::int(u));
                *s.pc.add(LEN - 1) as i32 as isize
            }
            None => 0,
        };
        s.pc = s.pc.offset(LEN as isize + off);
        Ctl::Next
    }
}
