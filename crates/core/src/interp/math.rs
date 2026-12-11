//! `Math.f(x)` as one instruction (docs/bytecode.md, "Math calls").
//!
//!   MathF A B C   [done]
//!
//! A is the window of the call as written (the B arguments already in R[A+4]...), C the function
//! (`MATH_FNS`), the last word the offset of the code after the call, from the next instruction.
//! The call as written follows the instruction: `Math` read, the property read off it and called
//! with the window. When the module's `Math` is the realm's object as the realm made it, its
//! property of that name still the realm's function, and every argument a number, R[A] is what
//! that function returns for them (its kernel, `Realm::math`, on the doubles; the result as the
//! builtin gives it, an int32 when it is one) and the instruction jumps over the call. Anything
//! else falls into the call as written. So a program that replaces `Math.max`, or `Math`, or
//! passes what is no number, runs what its text says.
//!
//! The proof is read, not assumed (`Table`, made with the realm's globals, `realm.rs`): the
//! module's binding by the value in its slot, the object's layout by its shape (a property added,
//! deleted or made an accessor changes it), the function by the value in its slot. It runs no
//! code of the program and raises nothing.
//!
//! One difference from the text: `Math` and its function are looked at after the arguments are
//! evaluated, and the text reads `Math.f` before them. Only an argument that replaces `Math` or
//! `Math.f` while it is evaluated can tell.
//!
//!   MathNF A B C   [done]
//!
//! The same call where its result flows into typed code (docs/language.md, "Inference": the call
//! as written, then `ToF64`): R[A] = `+Math.f(R[B], ...)`, a double. The arguments are the
//! registers from R[B] (any registers: a variable's own, or the window's), the proof and the
//! kernel are `MathF`'s, and the result is the kernel's double as it is, with no int32 made of it
//! and no conversion after. On the jump R[A] holds the double; otherwise nothing is written and
//! the code after the instruction runs: the arguments moved into the window where they are not
//! there, the call as written and its `ToF64` into R[A], where the jump lands after.

use super::{Ctl, St, reg, set};
use crate::native::MathKernel;
use crate::object::Obj;
use crate::opcode::{a, b, c};
use crate::rt::Shape;
use crate::value::Value;

/// The functions `MathF` names, by their number (C) and with the arguments each takes. The order
/// is part of the bytecode format: a name is added at the end.
pub const MATH_FNS: &[(&str, u8)] = &[
    ("abs", 1),
    ("sqrt", 1),
    ("floor", 1),
    ("ceil", 1),
    ("round", 1),
    ("trunc", 1),
    ("sign", 1),
    ("sin", 1),
    ("cos", 1),
    ("tan", 1),
    ("atan", 1),
    ("asin", 1),
    ("acos", 1),
    ("exp", 1),
    ("log", 1),
    ("log2", 1),
    ("cbrt", 1),
    ("fround", 1),
    ("min", 2),
    ("max", 2),
    ("atan2", 2),
    ("hypot", 2),
    ("pow", 2),
];

/// The number of the function `name` called with `args` arguments, if `MathF` has it.
pub fn math_fn(name: &str, args: usize) -> Option<usize> {
    MATH_FNS.iter().position(|(n, k)| *n == name && *k as usize == args)
}

/// The bits no slot holds: `Table::object` of a realm without a `Math`.
const NONE: u64 = Value::EXCEPTION.bits();

/// One function of the realm's `Math`: where its property is, the value the realm put there, and
/// its kernel.
#[derive(Clone, Copy)]
pub(crate) struct Entry {
    slot: *const Value,
    expected: u64,
    kernel: Option<MathKernel>,
}

/// What `MathF` proves a call against: the realm's `Math` object (its bits; a hole's for none,
/// which no slot holds), the module slot of the global `Math`, the shape the realm gave the object,
/// and each function of `MATH_FNS`.
pub(crate) struct Table {
    object: u64,
    global: usize,
    shape: *const Shape,
    fns: [Entry; MATH_FNS.len()],
}

impl Table {
    pub(crate) const EMPTY: Table =
        Table { object: NONE, global: 0, shape: core::ptr::null(), fns: [Entry { slot: core::ptr::null(), expected: 0, kernel: None }; MATH_FNS.len()] };

    /// The table of `math`, the `Math` object the realm just made (borrowed: the globals hold
    /// it) for its global `global`, with the kernels the realm names. A dictionary's shape proves
    /// nothing: no table.
    pub(crate) unsafe fn of(math: Value, global: usize, kernels: &[(&str, MathKernel)]) -> Table {
        unsafe {
            let mut t = Table::EMPTY;
            if !math.is_object() {
                return t;
            }
            let o = math.ptr::<Obj>();
            let shape = (*o).shape;
            if (*shape).dict {
                return t;
            }
            for (i, (name, args)) in MATH_FNS.iter().enumerate() {
                let Some(kernel) = kernels.iter().find(|(n, _)| n == name).map(|(_, k)| *k) else { continue };
                let fits = matches!((kernel, *args), (MathKernel::One(_), 1) | (MathKernel::Two(_), 2));
                let Some(slot) = (*shape).find(crate::build::intern(name)) else { continue };
                if !fits || (*shape).is_accessor(slot) {
                    continue;
                }
                let p = crate::property::slot_ptr(o, slot);
                t.fns[i] = Entry { slot: p, expected: (*p).bits(), kernel: Some(kernel) };
            }
            t.object = math.bits();
            t.global = global;
            t.shape = shape;
            t
        }
    }
}

/// What the function `f` of the realm's `Math` gives for the arguments at `args`, when the module
/// whose slots are `slots` has that object as its `Math`, untouched, and the arguments are numbers
/// (see the module comment).
#[inline(always)]
pub(crate) unsafe fn compute(slots: *const Value, f: usize, args: *const Value) -> Option<Value> {
    unsafe { number(slots, f, args).map(Value::literal) }
}

/// `compute`'s result as the kernel gives it: the double `MathNF` holds (`+r` of what `compute`
/// returns: an int32 there is this double).
#[inline(always)]
pub(crate) unsafe fn number(slots: *const Value, f: usize, args: *const Value) -> Option<f64> {
    unsafe {
        let t = &(*crate::realm::state()).math;
        // Without a `Math` the realm has no such global: no slot is read.
        if t.object == NONE {
            return None;
        }
        let math = *slots.add(t.global);
        if math.bits() != t.object || (*math.ptr::<Obj>()).shape != t.shape {
            return None;
        }
        let e = &t.fns[f];
        if e.slot.is_null() || (*e.slot).bits() != e.expected {
            return None;
        }
        let r = match e.kernel? {
            MathKernel::One(k) => k((*args).to_f64()?),
            MathKernel::Two(k) => k((*args).to_f64()?, (*args.add(1)).to_f64()?),
        };
        Some(r)
    }
}

/// Where the words `number` proves the function `f` by are, for compiled code to read them when
/// it runs (the table is the current context's, exchanged with it): the realm's `Math` object's
/// bits, its shape, the address of the function's slot (null: the table has no such function) and
/// the bits the realm put there; and the module slot of the global `Math`. `None`: this realm has
/// no `Math`, or no such function with a kernel.
#[cfg(feature = "jit")]
pub(crate) fn proof(f: usize) -> Option<[usize; 5]> {
    unsafe {
        let t = &raw const (*crate::realm::state()).math;
        if (*t).object == NONE || (*t).fns[f].slot.is_null() || (*t).fns[f].kernel.is_none() {
            return None;
        }
        let e = &raw const (*t).fns[f];
        Some([&raw const (*t).object as usize, &raw const (*t).shape as usize, &raw const (*e).slot as usize, &raw const (*e).expected as usize, (*t).global])
    }
}

/// The words of `MathF`: the instruction and its jump.
const MATH_LEN: usize = crate::opcode::len(crate::opcode::Op::MathF);
const _: () = assert!(crate::opcode::len(crate::opcode::Op::MathNF) == MATH_LEN);

/// `MathF A B C` + jump: R[A] = `Math.f(R[A+4], ...)` and the jump, or the next instruction.
#[inline(always)]
pub(super) unsafe fn op_mathf(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let w = reg(s, a(i));
        debug_assert!(b(i) == MATH_FNS[c(i)].1 as usize);
        let off = match compute(super::base::module_slots(s.k), c(i), w.add(4)) {
            Some(v) => {
                set(w, v);
                *s.pc.add(MATH_LEN - 1) as i32 as isize
            }
            None => 0,
        };
        s.pc = s.pc.offset(MATH_LEN as isize + off);
        Ctl::Next
    }
}

/// `MathNF A B C` + jump: R[A] = `+Math.f(R[B], ...)`, a double, and the jump, or the next
/// instruction (the module comment, "MathNF").
#[inline(always)]
pub(super) unsafe fn op_mathnf(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let off = match number(super::base::module_slots(s.k), c(i), reg(s, b(i))) {
            Some(r) => {
                set(reg(s, a(i)), Value::number(r));
                *s.pc.add(MATH_LEN - 1) as i32 as isize
            }
            None => 0,
        };
        s.pc = s.pc.offset(MATH_LEN as isize + off);
        Ctl::Next
    }
}
