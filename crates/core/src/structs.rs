//! Typed fields (docs/objects.md, "Class layouts", "Typed layouts"): a class's instance whose
//! layout has fields declared `f64` / `i32` (`Proto::layout_fields`) gets a typed layout
//! (`shape::layout`, "Typed layouts"), whose numbers' slots each hold a number of one kind, a
//! double (`F64`) or an int32 (`I32`), from the moment the object is made for as long as it keeps
//! that shape. Four things make one: `new` (`func::new_this`: every number's slot a zero of its
//! kind, then the constructors run), `NewStruct`, a `new` made without its call
//! (`interp::calls::new_struct`: each number field given its argument, which must already be a
//! number, as its kind holds it; a class whose instance shape is the layout of exactly its own
//! fields, `is_layout_of`, any other field its argument or its initialiser's constant,
//! `Proto::layout_values`, which the verifier proves of its kind), a host's value of a class (`host::new_struct`: the
//! host's numbers as their slots hold them, the other fields zeros), and `NewObj` of an object
//! literal made in a typed layout (docs/objects.md, "Literal layouts": `shape::literal_shape`
//! with kinds; each value it moves into a number's slot a double or an int32 as the slot's kind
//! says, which the verifier proves, in compiled code as in the interpreter).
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
//!   `interp/jit`): a number converted in place, anything else to the generic path; no site of
//!   the shared cache (`poly.rs`) is ever filled for such a slot, so such a site looks the write
//!   up each time;
//! - `Object.defineProperty` of a field's value (`descriptor::define_own`): converted the same;
//!   a builtin's definition (`property::define`) converts with no code run (NaN for an object);
//! - a class's field definition (`DefField`, `interp/define.rs`): a number converted in place, any
//!   other value with ToNumber first, then the definition with the number; a base class's fields
//!   defined at once (`InitFields`, `interp/classes.rs`): its initialisers' constants, each of its
//!   field's kind (`Proto::layout_values`, which the verifier proves; a string's field is never a
//!   number's);
//! - the typed instructions (`SetFieldF` / `SetFieldW`): a value of the slot's kind already.
//!
//! What cannot keep it moves the object to an ordinary shape, whose slots are still what they
//! held: `freeze`, a field made read-only or an accessor, a property added (not an internal key: a
//! private name, a `WeakMap` entry keep the kinds) or deleted, a new prototype, the object made a
//! prototype.
//!
//! A field of kind `Dyn` is any other field (`pos: Vec3`, `m: f64[]`, a field of no number kind):
//! a slot of the layout like the others (there from `new`,
//! undefined until written) that holds any value, read and written as an ordinary data property's,
//! never converted. `kind` does not name it: every path that converts asks `kind`, and such a
//! field has nothing to convert.
//!
//! The slot of a typed field instruction is found when its guard is proved (`slot_of`): the
//! receiver's shape's slot of that name, of the instruction's kind, which the instruction keeps
//! with the shape it caches (its operand C). A class that extends another whose fields the
//! compiler cannot count has its fields' slots known only so.

use crate::number::to_int32;
use crate::rt::Shape;
use crate::value::Value;
use crate::vm::Ty;

/// The most fields a typed layout has (a class's, a literal's): an instance's inline slots, a size
/// class of their own below `MAX_SMALL` (`func::MAX_INSTANCE_SLOTS`).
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

/// The kind of slot `slot` of an object of `shape`, when that is a typed layout's field of a
/// number kind (any other field's slot is an ordinary one's: nothing converts it).
///
/// # Safety
///
/// `shape` is a live shape.
#[inline]
pub(crate) unsafe fn kind(shape: *const Shape, slot: usize) -> Option<Ty> {
    unsafe { (*shape).kinds.as_deref().and_then(|k| k.get(slot).copied()).filter(|k| *k != Ty::Dyn) }
}

/// Whether slot `slot` of objects of `shape` is a typed field named `atom` of `kind`: what a field
/// group of compiled code is proved by, its slots fixed when it was compiled
/// (`interp::jit::prove_fields`).
///
/// # Safety
///
/// `shape` is a live shape.
#[inline]
#[cfg_attr(not(feature = "jit"), allow(dead_code))]
pub(crate) unsafe fn is_field(shape: *const Shape, slot: usize, atom: u32, kind: Ty) -> bool {
    unsafe { (&(*shape).keys).get(slot) == Some(&atom) && self::kind(shape, slot) == Some(kind) }
}

/// Whether `shape` is the layout of exactly `fields` (names and kinds, in slot order): no other
/// key, each a plain data property (no flag) in an inline slot, each slot of the field's kind
/// (`Dyn` for a shape without kinds). What a class's instance shape is proved by before `NewStruct`
/// writes its fields by their places in the list (`Proto::inst_whole`, `func::new_this`).
///
/// # Safety
///
/// `shape` is a live shape.
pub(crate) unsafe fn is_layout_of(shape: *const Shape, fields: &[(u32, Ty)]) -> bool {
    unsafe {
        let s = &*shape;
        if s.dict || s.keys.len() != fields.len() || (s.inline_cap as usize) < fields.len() {
            return false;
        }
        fields.iter().enumerate().all(|(i, &(atom, kind))| {
            s.keys[i] == atom && s.flag(i) == 0 && s.kinds.as_deref().map_or(Ty::Dyn, |k| k.get(i).copied().unwrap_or(Ty::Dyn)) == kind
        })
    }
}

/// The inline slot in which objects of `shape` (a plain object's) have an own data property named
/// `atom`, of any kind (a typed layout's number too, whose slot holds the value a read gives):
/// what a declared field's read (`GetFieldD`) caches with the shape, and what a field group's read
/// of it is proved by (`is_value_field`). Not a dictionary's shape, which changes in place.
///
/// # Safety
///
/// `shape` is a live shape.
#[inline]
pub(crate) unsafe fn data_slot(shape: *const Shape, atom: u32) -> Option<usize> {
    unsafe {
        let s = &*shape;
        if s.dict {
            return None;
        }
        let slot = s.find(atom)?;
        (slot < (s.inline_cap as usize).min(256) && !s.is_accessor(slot)).then_some(slot)
    }
}

/// `data_slot`, of a property a write may store any value into: writable, and of no number kind (a
/// typed slot's write converts: `SetPropNum`, the generic write). What a declared field's write
/// (`SetFieldD`) caches with the shape.
///
/// # Safety
///
/// `shape` is a live shape.
#[inline]
pub(crate) unsafe fn store_slot(shape: *const Shape, atom: u32) -> Option<usize> {
    unsafe {
        let slot = data_slot(shape, atom)?;
        ((*shape).flag(slot) & crate::rt::READONLY == 0 && kind(shape, slot).is_none()).then_some(slot)
    }
}

/// Whether slot `slot` of objects of `shape` is the one `data_slot` (`write`: `store_slot`) finds
/// for `atom`: what a field group's read or write of a declared field of any kind is proved by
/// (`interp::jit::prove_fields`).
///
/// # Safety
///
/// `shape` is a live shape.
#[inline]
#[cfg_attr(not(feature = "jit"), allow(dead_code))]
pub(crate) unsafe fn is_value_field(shape: *const Shape, slot: usize, atom: u32, write: bool) -> bool {
    unsafe { (&(*shape).keys).get(slot) == Some(&atom) && (if write { store_slot(shape, atom) } else { data_slot(shape, atom) }) == Some(slot) }
}

/// The slot of the typed field named `atom` of `kind` in objects of `shape`, if it has one: what a
/// typed field instruction's guard is proved by before it caches the shape and the slot. A slot
/// with a kind is one of the layout's, an inline one (`shape::layout`).
///
/// # Safety
///
/// `shape` is a live shape.
#[inline]
pub(crate) unsafe fn slot_of(shape: *const Shape, atom: u32, kind: Ty) -> Option<usize> {
    unsafe {
        (*shape).kinds.as_ref()?;
        let slot = (*shape).find(atom)?;
        (self::kind(shape, slot) == Some(kind)).then_some(slot)
    }
}
