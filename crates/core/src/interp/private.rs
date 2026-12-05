//! Private names: a class's `#x` fields, the brand its private methods and accessors check, and
//! `#x in o` (the compiler's side is `compile/private.rs`).
//!
//! A private name is a symbol no program can spell (`rt::new_private_symbol`), made each time
//! the class that declares it is evaluated (`NewPriv`): two evaluations of one class body have
//! different names, so an object made by one is no instance of the other. A field is an own
//! hidden property of the object under that key, added once (`DefPriv`) and then read and
//! written in place, so the shapes serve it as any property: what makes it private is that its
//! key is internal (`rt::is_internal_key`), which every listing of keys, copy, spread, JSON and
//! closing (`Integrity::flags`) leaves alone, and a closed object still takes (`property::add`).
//! A private method or accessor is not stored per object: the class keeps the functions, and an
//! object that its constructor initialised gets one more private name of the class's, its brand,
//! which the access checks first (`CheckPriv`). A static one is the same on the constructor,
//! with a brand of its own.
//!
//! What differs from a property, and is these opcodes' alone: the name is looked up on the
//! object itself, never on its prototypes, and nowhere else (a proxy's own, with no trap; any
//! object's, closed or not); a name the object does not have is a TypeError, for a read and for a
//! write, which never adds it; a field is always writable (closing leaves its flags alone, and
//! these opcodes do not look at them); a second add is a TypeError.
//!
//! The reads and writes of a field and the brand check cache the receiver's shape and the key in
//! the instruction (the words after it):
//!
//!   GetPriv, SetPriv   [op A B C] [key] [shape: 2 words] [slot]
//!   CheckPriv          [op A B C] [key] [shape: 2 words] [name]
//!
//! The key is the private name the cache was proved for: the same instruction runs for every
//! evaluation of its class, each with names of its own. `slot` is an inline slot, or (`EXTRA`) a
//! slot of the overflow array. A site that meets a second shape asks the shared cache next
//! (`poly.rs`, as an own slot of (shape, key)); a dictionary shape proves nothing.

use super::props::{cached_shape, write_shape};
use super::{Ctl, St, poly, reg, set};
use crate::error::describe;
use crate::object::{Obj, Object, incref_if_heap, inline_slots};
use crate::opcode::{Op as O, a, b, c, len};
use crate::property::{add, slot_ptr};
use crate::rt::{self, HIDDEN};
use crate::value::Value;
use crate::vm::Vm;

/// The words of the cached instructions.
const GET_LEN: usize = len(O::GetPriv);
const SET_LEN: usize = len(O::SetPriv);
const CHECK_LEN: usize = len(O::CheckPriv);
const _: () = assert!(GET_LEN == 5 && SET_LEN == 5 && CHECK_LEN == 5);

/// The cached slot is one of the overflow array.
const EXTRA: u32 = 1 << 31;

/// `DefPriv` mode: the name is a field's, the value its initial value.
pub const PRIV_FIELD: u32 = 0;
/// `DefPriv` mode: the name is a class's brand.
pub const PRIV_BRAND: u32 = 1;

/// `CheckPriv` C: the brand is a static one's (the class itself has it).
pub const PRIV_STATIC: u32 = 1;
/// `CheckPriv` C: the access is a write (only the message differs).
pub const PRIV_WRITE: u32 = 2;

/// A private name's description, for a message.
fn text(key: u32) -> String {
    String::from_utf16_lossy(&rt::symbol_description(key).unwrap_or_default())
}

/// The key of the private name `k`: a symbol whose key no program can spell (`NewPriv` made it).
/// The name reaches an opcode from a binding of its class (a register, a cell, a module slot),
/// which the verifier does not prove holds one: anything else names no private member, which no
/// object has. So the slow paths never take a public key for a private one: a private member is
/// a data property the class added (`DefPriv`), read and written in place.
#[inline(always)]
fn private_key(k: Value) -> Option<u32> {
    (k.is_symbol() && rt::is_internal_key(k.symbol_key())).then(|| k.symbol_key())
}

/// The description of a private name in `k`, for a message (see `private_key`).
fn name_text(k: Value) -> String {
    match private_key(k) {
        Some(key) => text(key),
        None => "#<no private name>".to_string(),
    }
}

/// `NewPriv A` + atom: R[A] = a new private name, described by the atom's text.
#[inline(always)]
pub(super) unsafe fn op_newpriv(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let name = check!(s, new_name(s.vm, *s.pc.add(1)));
        set(reg(s, a(i)), name);
        s.pc = s.pc.add(len(O::NewPriv));
        Ctl::Next
    }
}

/// A new private name (a symbol), or `EXCEPTION`: the RangeError of a symbol table that is full
/// (`rt::new_private_symbol`).
#[inline(never)]
unsafe fn new_name(vm: *mut Vm, atom: u32) -> Value {
    let units: Vec<u16> = rt::atom_name(atom).encode_utf16().collect();
    match rt::new_private_symbol(&units) {
        Some(key) => Value::symbol(key),
        None => unsafe { rt::throw_symbols_full(vm) },
    }
}

/// `DefPriv A B C` + mode: R[A] (an object: the instance being made, or a class) gets the
/// private name R[C], holding R[B] (`PRIV_FIELD`: PrivateFieldAdd) or undefined (`PRIV_BRAND`:
/// PrivateMethodOrAccessorAdd of a class's methods). An object that has it already is a
/// TypeError: a constructor that returned the same object to two derived classes' `super()`.
#[inline(always)]
pub(super) unsafe fn op_defpriv(s: &mut St, i: u32) -> Ctl {
    unsafe {
        check!(s, def_priv(s.vm, *reg(s, a(i)), *reg(s, b(i)), *reg(s, c(i)), *s.pc.add(1)));
        s.pc = s.pc.add(len(O::DefPriv));
        Ctl::Next
    }
}

#[inline(never)]
unsafe fn def_priv(vm: *mut Vm, o: Value, v: Value, k: Value, mode: u32) -> Value {
    unsafe {
        let Some(key) = private_key(k) else {
            return (*vm).throw_type_error("Cannot define a private member: its name is no private name");
        };
        // The compiler defines them on `this` in a class's `%init` and on the class itself;
        // bytecode of another's (a file the verifier accepts) may name any register.
        if !o.is_object() {
            return (*vm).throw_type_error(&format!("Cannot define private member {} on {}", text(key), describe(o)));
        }
        let obj = o.ptr::<Obj>();
        if (*(*obj).shape).find(key).is_some() {
            let msg = if mode == PRIV_BRAND {
                format!("Cannot initialize private methods of class {} twice on the same object", text(key))
            } else {
                format!("Cannot initialize {} twice on the same object", text(key))
            };
            return (*vm).throw_type_error(&msg);
        }
        let v = if mode == PRIV_BRAND { Value::UNDEFINED } else { v };
        incref_if_heap(v);
        // Not refused on a closed object: the key is internal.
        add(obj, key, v, HIDDEN);
        Value::UNDEFINED
    }
}

/// Where the private name `k` is in `x`, if `x` is an object that has it: the place the site
/// at `pc` caches, in its own words while it has seen no other shape, in the shared cache after.
/// Only a data property is one (`private_key`).
#[inline(always)]
unsafe fn find(pc: *mut u32, x: Value, k: Value, set: bool) -> Option<*mut Value> {
    unsafe {
        let key = private_key(k)?;
        if !x.is_object() {
            return None;
        }
        let o = x.ptr::<Obj>();
        let shape = (*o).shape;
        let mine = cached_shape(pc.add(2));
        let shared = !mine.is_null() && (mine != shape || *pc.add(1) != key);
        if shared && let Some(slot) = poly::own_slot(shape, key, set) {
            return Some(slot_ptr(o, slot));
        }
        let slot = (*shape).find(key)?;
        if (*shape).is_accessor(slot) {
            return None;
        }
        if (*shape).dict || cfg!(feature = "no-ic") {
            return Some(slot_ptr(o, slot));
        }
        let cap = (*shape).inline_cap as usize;
        if shared {
            let kind = match (slot < cap, set) {
                (true, false) => poly::GET_INLINE,
                (false, false) => poly::GET_EXTRA,
                (true, true) => poly::SET_INLINE,
                (false, true) => poly::SET_EXTRA,
            };
            poly::fill(shape, key, kind, if slot < cap { slot } else { slot - cap }, 0);
        } else {
            *pc.add(1) = key;
            write_shape(pc.add(2), shape);
            // A brand check has the name of the member in that word.
            if (*pc & 0xff) as u8 != O::CheckPriv as u8 {
                *pc.add(4) = if slot < cap { slot as u32 } else { (slot - cap) as u32 | EXTRA };
            }
        }
        Some(slot_ptr(o, slot))
    }
}

/// The receiver has the cached shape and the key is the cached one: the address of the slot.
#[inline(always)]
unsafe fn cached(pc: *const u32, x: Value, k: Value) -> Option<*mut Value> {
    unsafe {
        if x.is_object() && (*x.ptr::<Obj>()).shape == cached_shape(pc.add(2)) && k.symbol_key() == *pc.add(1) {
            let slot = *pc.add(4);
            let o = x.ptr::<Object>();
            return Some(if slot & EXTRA == 0 { inline_slots(o).add(slot as usize) } else { (*o).extra.add((slot & !EXTRA) as usize) });
        }
        None
    }
}

/// `GetPriv A B C` + cache: R[A] = R[B].#name, the name in R[C] (a field's).
#[inline(always)]
pub(super) unsafe fn op_getpriv(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, b(i));
        let k = *reg(s, c(i));
        let v = match cached(s.pc, x, k) {
            Some(p) => {
                let v = *p;
                incref_if_heap(v);
                v
            }
            None => check!(s, get_slow(s.vm, s.pc as *mut u32, x, k)),
        };
        set(reg(s, a(i)), v);
        s.pc = s.pc.add(GET_LEN);
        Ctl::Next
    }
}

#[inline(never)]
unsafe fn get_slow(vm: *mut Vm, pc: *mut u32, x: Value, k: Value) -> Value {
    unsafe {
        match find(pc, x, k, false) {
            Some(p) => {
                let v = *p;
                incref_if_heap(v);
                v
            }
            None => missing(vm, x, &name_text(k), false),
        }
    }
}

/// `SetPriv A B C` + cache: R[A].#name = R[B], the name in R[C] (a field's).
#[inline(always)]
pub(super) unsafe fn op_setpriv(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, a(i));
        let v = *reg(s, b(i));
        let k = *reg(s, c(i));
        match cached(s.pc, x, k) {
            Some(p) => {
                incref_if_heap(v);
                set(p, v);
            }
            None => {
                check!(s, set_slow(s.vm, s.pc as *mut u32, x, k, v));
            }
        }
        s.pc = s.pc.add(SET_LEN);
        Ctl::Next
    }
}

#[inline(never)]
unsafe fn set_slow(vm: *mut Vm, pc: *mut u32, x: Value, k: Value, v: Value) -> Value {
    unsafe {
        match find(pc, x, k, true) {
            Some(p) => {
                incref_if_heap(v);
                set(p, v);
                Value::UNDEFINED
            }
            None => missing(vm, x, &name_text(k), true),
        }
    }
}

/// The TypeError of a private name `name` the receiver does not have (V8's messages).
#[cold]
#[inline(never)]
unsafe fn missing(vm: *mut Vm, x: Value, name: &str, write: bool) -> Value {
    let msg = match (x == Value::UNDEFINED || x == Value::NULL, write) {
        (true, false) => format!("Cannot read properties of {} (reading '{name}')", describe(x)),
        (true, true) => format!("Cannot set properties of {} (setting '{name}')", describe(x)),
        (false, false) => format!("Cannot read private member {name} from an object whose class did not declare it"),
        (false, true) => format!("Cannot write private member {name} to an object whose class did not declare it"),
    };
    unsafe { (*vm).throw_type_error(&msg) }
}

/// `CheckPriv A B C` + cache, name: R[A] has the brand R[B], or this is a TypeError: the access
/// to a private method or accessor of R[A] (C: `PRIV_STATIC`, `PRIV_WRITE`). The last word is
/// the atom of the member's name, for the message.
#[inline(always)]
pub(super) unsafe fn op_checkpriv(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, a(i));
        let k = *reg(s, b(i));
        if !(x.is_object() && (*x.ptr::<Obj>()).shape == cached_shape(s.pc.add(2)) && k.symbol_key() == *s.pc.add(1)) {
            check!(s, check_slow(s.vm, s.pc as *mut u32, x, k, c(i) as u32));
        }
        s.pc = s.pc.add(CHECK_LEN);
        Ctl::Next
    }
}

#[inline(never)]
unsafe fn check_slow(vm: *mut Vm, pc: *mut u32, x: Value, k: Value, mode: u32) -> Value {
    unsafe {
        if find(pc, x, k, false).is_some() {
            return Value::UNDEFINED;
        }
        if x == Value::UNDEFINED || x == Value::NULL {
            return missing(vm, x, &rt::atom_name(*pc.add(4)), mode & PRIV_WRITE != 0);
        }
        let class = name_text(k);
        let msg = if mode & PRIV_STATIC != 0 {
            format!("Receiver must be class {class}")
        } else {
            format!("Receiver must be an instance of class {class}")
        };
        (*vm).throw_type_error(&msg)
    }
}

/// `HasPriv A B C` + name: R[A] = `#name in R[B]`, R[C] the name (a field's) or the brand (a
/// method's or an accessor's); the atom of `#name` for the message. A TypeError for a primitive,
/// as for `in`.
#[inline(always)]
pub(super) unsafe fn op_haspriv(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let r = check!(s, has_priv(s.vm, *reg(s, b(i)), *reg(s, c(i)), *s.pc.add(1)));
        set(reg(s, a(i)), r);
        s.pc = s.pc.add(len(O::HasPriv));
        Ctl::Next
    }
}

#[inline(never)]
unsafe fn has_priv(vm: *mut Vm, x: Value, k: Value, name: u32) -> Value {
    unsafe {
        if !x.is_object() {
            let msg = format!("Cannot use 'in' operator to search for '{}' in {}", rt::atom_name(name), describe(x));
            return (*vm).throw_type_error(&msg);
        }
        Value::bool(private_key(k).is_some_and(|key| (*(*x.ptr::<Obj>()).shape).find(key).is_some()))
    }
}

/// Forgets the shape the instruction at `pc` caches, if it is one of these (`Vm::forget_shapes`).
pub(crate) fn forget(op: O, code: &mut [u32], pc: usize) {
    if matches!(op, O::GetPriv | O::SetPriv | O::CheckPriv) {
        code[pc + 2] = 0;
        code[pc + 3] = 0;
    }
}
