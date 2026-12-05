//! Struct classes (docs/objects.md, "Struct instances"): the instances of a class whose constructor
//! lists its fields (`Proto::struct_fields`) have one closed shape for life (`shape::struct_shape`)
//! whose slots each hold a number of one kind, a double (`F64`) or an int32 (`I32`), from the
//! moment the object is made to its end. Three things make one: `new` (`func::new_this`: every
//! slot a zero of its kind, then the constructor runs), `NewStruct`, a `new` made without its call
//! (`interp::calls::new_struct`: each number field given its argument, which must already be a
//! number, as its kind holds it), and a host's struct value (`host::new_struct`: the host's
//! numbers as their slots hold them, the other fields zeros).
//!
//! That invariant is what the typed field instructions read by (`interp/fields.rs`: a slot of a
//! shape the guard matched is read as a raw double or int32), so every store into such a slot,
//! from any code, converts first, as a `Float64Array` element's does: `+x` for an `F64` slot, `x |
//! 0` for an `I32` one (`value_of_kind` for a number, `of_kind` after a conversion). The stores,
//! and where each converts:
//!
//! - a generic write (`props::set_prop_slow`, `named::set_named`: the interpreter's uncached path,
//!   the builtins' and the C API's `set`, `Object.assign`, `Reflect.set` through `define_own`):
//!   ToNumber first (it can run the program's `valueOf`), then the write again with the number;
//! - the cached form of an untyped write (`SetPropNum`, in the interpreter and in compiled code,
//!   `interp/jit.rs`): a number converted in place, anything else to the generic path; no site of
//!   the shared cache (`poly.rs`) is ever filled for such a slot, so such a site looks the write
//!   up each time;
//! - `Object.defineProperty` of a field's value (`descriptor::define_own`): converted the same;
//!   a builtin's definition (`property::define`) converts with no code run (NaN for an object);
//! - the typed instructions (`SetFieldF` / `SetFieldW`): a value of the slot's kind already.
//!
//! What cannot keep it is refused or moves the object to an ordinary shape: a field is `FIXED`, so
//! `delete` and a redefinition as an accessor are TypeErrors; the shape is not extensible, so an add
//! is a TypeError (strict code) and so is a new prototype; `freeze`, a field made read-only and an
//! internal key added (a private name, a `WeakMap` entry) move it to a shape without `kinds`, an
//! ordinary object whose slots are still numbers.
//!
//! A field of kind `Dyn` is a reference (`pos: Vec3`, `m: f64[]`): a slot of the struct's shape
//! like the others (`FIXED`, there from `new`, undefined until written) that holds any value, read
//! and written as an ordinary data property's, never converted. `kind` does not name it: every
//! path that converts asks `kind`, and a reference has nothing to convert.

use crate::number::to_int32;
use crate::rt::Shape;
use crate::value::Value;
use crate::vm::Ty;

/// The most fields a struct class has: its instances' inline slots, a size class of their own
/// below `MAX_SMALL` (`func::MAX_INSTANCE_SLOTS`).
pub const MAX_FIELDS: usize = 32;

/// What a slot of `kind` starts as: `+0` of its kind, undefined for a reference.
#[inline(always)]
pub(crate) fn zero(kind: Ty) -> Value {
    match kind {
        Ty::I32 => Value::int(0),
        Ty::F64 => Value::double(0.0),
        Ty::Dyn => Value::UNDEFINED,
    }
}

/// The number `n` as a slot of `kind` holds it: a double for `F64` (any NaN the canonical one), the
/// int32 `n | 0` for `I32`.
#[inline(always)]
pub(crate) fn of_kind(kind: Ty, n: f64) -> Value {
    if kind == Ty::I32 { Value::int(to_int32(n)) } else { Value::number(n) }
}

/// A number value as a slot of `kind` holds it, without a conversion when it already is one.
#[inline(always)]
pub(crate) fn value_of_kind(kind: Ty, v: Value) -> Option<Value> {
    if kind == Ty::I32 {
        if v.is_int() { Some(v) } else { v.to_f64().map(|n| Value::int(to_int32(n))) }
    } else if v.is_double() {
        Some(v)
    } else if v.is_int() {
        Some(Value::double(v.as_int() as f64))
    } else {
        None
    }
}

/// The kind of slot `slot` of an object of `shape`, when that is a struct shape's field of a
/// number kind (a reference's slot is an ordinary one's: nothing converts it).
///
/// # Safety
///
/// `shape` is a live shape.
#[inline]
pub(crate) unsafe fn kind(shape: *const Shape, slot: usize) -> Option<Ty> {
    unsafe { (*shape).kinds.as_deref().and_then(|k| k.get(slot).copied()).filter(|k| *k != Ty::Dyn) }
}

/// Whether slot `slot` of objects of `shape` is a struct's field named `atom` of `kind`: what a
/// typed field instruction's guard is proved by before it caches the shape.
///
/// # Safety
///
/// `shape` is a live shape.
#[inline]
pub(crate) unsafe fn is_field(shape: *const Shape, slot: usize, atom: u32, kind: Ty) -> bool {
    unsafe { (&(*shape).keys).get(slot) == Some(&atom) && self::kind(shape, slot) == Some(kind) }
}
