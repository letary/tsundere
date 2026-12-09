//! The opcodes that define, test and delete properties without a cache: what a class and an
//! object literal define (`DefProp`: a data property, a getter, a setter, never through a setter;
//! `DefField`, a class's instance field, the one with a cache),
//! a computed key converted once before its value is evaluated (`ToKey`), object spread
//! (`CopyProps`), `in`, and `delete`. The meaning of each is `property.rs`'s.

use super::classes::SUPER_KEY_REG;
use super::props::{EPOCH_SET, SET_LEN, cached_shape, write_shape};
use super::{Ctl, St, next, reg, set};
use crate::error::{describe, describe_name};
use crate::func;
use crate::js::Js;
use crate::object::{
    Array, Closure, Header, KIND_ARRAY, KIND_CLOSURE, KIND_NATIVE, Native, Obj, Object, decref_if_heap, incref_if_heap, inline_slots,
    is_function_kind,
};
use crate::opcode::{a, b, c};
use crate::property::{Def, copy_props, define, define_checked, delete_slot, has_property, refused};
use crate::rt::{self, ATOM_LENGTH, ATOM_NAME, ATOM_PROTOTYPE, FIXED, HIDDEN, READONLY};
use crate::string::{self, convert};
use crate::value::Value;
use crate::vm::Vm;

/// `DefProp` mode bits (C): what is defined.
pub const DEF_GETTER: u32 = 1;
pub const DEF_SETTER: u32 = 2;
/// Not enumerable (a class member).
pub const DEF_HIDDEN: u32 = 4;
/// The value is a function defined under a computed key: an anonymous one is named after it.
pub const DEF_NAME: u32 = 8;
/// `__proto__: v` in an object literal: no property is defined; the value becomes the object's
/// prototype when it is an object or null, and is ignored otherwise (ECMA-262 13.2.5.5,
/// PropertyDefinitionEvaluation). Alone: no other bit with it.
pub const DEF_PROTO: u32 = 16;

/// The key of `DefProp` / `GetSuper`'s key word: an atom, or (top bit) the register of a key that
/// `ToKey` converted.
unsafe fn key_atom(s: &St, key: u32) -> u32 {
    unsafe {
        if key & SUPER_KEY_REG == 0 {
            return key;
        }
        let k = *s.base.add((key & 0xff) as usize);
        // A converted key is a string, a symbol or a number (a BigInt as an object pattern's key
        // keeps it): no JS runs.
        if k.is_string() {
            string::atom_of(k.ptr())
        } else if k.is_symbol() {
            k.symbol_key()
        } else if k.is_bigint() {
            crate::bigint::with_text(k, 10, crate::rt::intern_wtf8)
        } else {
            convert::number_key(k.to_f64().unwrap_or(f64::NAN))
        }
    }
}

/// `DefProp A B C` + key: defines the own property key of R[A] (a plain object or a function) with
/// R[B] as C says: a data property, a getter or a setter, enumerable or not (`property::define`).
/// What JS refuses is a TypeError: a class field over a property the parent's constructor made
/// not configurable, or on an object it closed (`property::define_checked`).
#[inline(always)]
pub(super) unsafe fn op_defprop(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let atom = key_atom(s, *s.pc.add(1));
        let (o, v, mode) = (*reg(s, a(i)), *reg(s, b(i)), c(i) as u32);
        check!(s, def_prop(s.vm, s.base, o, atom, v, mode));
        s.pc = s.pc.add(2);
        Ctl::Next
    }
}

/// `UNDEFINED`, or `EXCEPTION`. The receiver is tested here, not proved by the verifier: a
/// class's fields are defined on `this`, which the class's `%init` gets from its caller.
#[inline(never)]
unsafe fn def_prop(vm: *mut Vm, base: *mut Value, o: Value, atom: u32, v: Value, mode: u32) -> Value {
    unsafe {
        if !o.is_object() {
            let msg = format!("Cannot define property {} on {}", describe_name(atom), describe(o));
            return (*vm).throw_type_error(&msg);
        }
        if mode & DEF_PROTO != 0 {
            // The literal's own object, extensible and on no chain yet: nothing refuses.
            if v.is_object() || v == Value::NULL {
                let _ = crate::closing::set_prototype(o, v);
            }
            return Value::UNDEFINED;
        }
        let o = o.ptr::<Obj>();
        let def = if mode & DEF_GETTER != 0 {
            Def::Getter
        } else if mode & DEF_SETTER != 0 {
            Def::Setter
        } else {
            Def::Data
        };
        if mode & DEF_NAME != 0
            && v.is_object()
            && (*v.ptr::<Header>()).kind == KIND_CLOSURE
            && (*(*v.ptr::<Closure>()).proto).name.starts_with('<')
        {
            let name = rt::atom_string(atom);
            define(v.ptr(), ATOM_NAME, name, Def::Data, HIDDEN | READONLY);
            decref_if_heap(name);
        }
        match define_checked(o, atom, v, def, if mode & DEF_HIDDEN != 0 { HIDDEN } else { 0 }) {
            None => Value::UNDEFINED,
            Some(why) => refused(Js::frame(vm, base), why, atom),
        }
    }
}

/// In `DefField`'s last cache word: the cached shape is the receiver's own and the word's low bits
/// the slot of the field it has already (a class's layout), not the shape an add arrives at.
pub const FIELD_THERE: u32 = 1 << 31;
/// With `FIELD_THERE`: the slot is a typed layout's number of kind `F64` / `I32` (`structs.rs`),
/// which takes a number converted to its kind.
pub const FIELD_F64: u32 = 1 << 30;
pub const FIELD_I32: u32 = 1 << 29;
/// The slot's bits of a `FIELD_THERE` word.
pub const FIELD_SLOT: u32 = FIELD_I32 - 1;

/// `DefField A B` + name + cache: a class's instance field `name` defined on R[A] with R[B], as
/// `DefProp` defines a data property (enumerable, writable, configurable; never through a setter),
/// cached for the cases every `new` of the class meets: a plain extensible object of the shape the
/// cached one adds to (its `parent`), which gets the field in a free inline slot (the cache's last
/// word) and moves to the cached shape; or the shape itself, the field there from the instance's
/// `new` (a class's layout), whose slot takes the value (a typed layout's number a number converted
/// to its kind: `structs.rs`). A definition looks nothing up the chain, so the receiver's shape
/// alone proves it: no epoch. The cache words are empty until the slow path fills them.
#[inline(always)]
pub(super) unsafe fn op_deffield(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let x = *reg(s, a(i));
        let v = *reg(s, b(i));
        if !def_field_cached(s.pc, x, v) {
            check!(s, def_field_slow(s.vm, s.base, s.pc as *mut u32, x, v));
        }
        s.pc = s.pc.add(SET_LEN);
        Ctl::Next
    }
}

/// `DefField`'s cached forms at `pc` (see `op_deffield`), on `x` with `v` (both borrowed): whether
/// one of them did the definition.
#[inline(always)]
unsafe fn def_field_cached(pc: *const u32, x: Value, v: Value) -> bool {
    unsafe {
        let child = cached_shape(pc.add(2));
        let word = *pc.add(EPOCH_SET);
        let shape = if x.is_object() { (*x.ptr::<Obj>()).shape } else { core::ptr::null() };
        if !child.is_null()
            && word & FIELD_THERE != 0
            && shape == child as *const crate::rt::Shape
            && let Some(v) = there_value(word, v)
        {
            // The field is the instance's from its `new` (a class's layout): its value written.
            let at = inline_slots(x.ptr::<Object>()).add((word & FIELD_SLOT) as usize);
            incref_if_heap(v);
            let old = *at;
            *at = v;
            decref_if_heap(old);
            true
        } else if !child.is_null() && word & FIELD_THERE == 0 && shape == (*child).parent as *const crate::rt::Shape {
            incref_if_heap(v);
            *inline_slots(x.ptr::<Object>()).add(word as usize) = v;
            (*x.ptr::<Obj>()).shape = child;
            true
        } else {
            false
        }
    }
}

/// `DefField` at `pc` on `x` with `v` (both borrowed), as its handler does it: `UNDEFINED`, or
/// `EXCEPTION`. What compiled code calls where it does not write the cached forms itself.
///
/// # Safety
///
/// `pc` is a `DefField` of the running function of the frame at `base`.
#[cfg_attr(not(feature = "jit"), allow(dead_code))]
pub(crate) unsafe fn def_field(vm: *mut Vm, base: *mut Value, pc: *mut u32, x: Value, v: Value) -> Value {
    unsafe { if def_field_cached(pc, x, v) { Value::UNDEFINED } else { def_field_slow(vm, base, pc, x, v) } }
}

/// What the slot of a `FIELD_THERE` cache takes for `v`: `v`, or a typed layout's number `v` as
/// its kind holds it; `None` for a value that is no number there, which the slow path converts.
#[inline(always)]
fn there_value(word: u32, v: Value) -> Option<Value> {
    match word & (FIELD_F64 | FIELD_I32) {
        0 => Some(v),
        FIELD_I32 => crate::structs::value_of_kind(crate::vm::Ty::I32, v),
        _ => crate::structs::value_of_kind(crate::vm::Ty::F64, v),
    }
}

/// `UNDEFINED`, or `EXCEPTION`: `DefProp`'s definition, and the cache filled when it was an add
/// to a free inline slot of a plain object that the cached form can replay (an extensible tree
/// shape that is no prototype's, whose change of shape moves the epoch: `property::reshape`; the
/// name not `__proto__`), or a write of a field the object had (a class's layout). A typed
/// layout's number (`structs.rs`) takes a number: any other value is converted first, as every
/// store into it is (ToNumber, which can run the program's code), then defined.
#[inline(never)]
unsafe fn def_field_slow(vm: *mut Vm, base: *mut Value, pc: *mut u32, x: Value, v: Value) -> Value {
    unsafe {
        let atom = *pc.add(1);
        let plain = x.is_object() && (*x.ptr::<Header>()).kind == crate::object::KIND_OBJECT;
        let number = if plain
            && v.to_f64().is_none()
            && let Some(slot) = (*(*x.ptr::<Obj>()).shape).find(atom)
            && crate::structs::kind((*x.ptr::<Obj>()).shape, slot).is_some()
        {
            match convert::to_number(Js::frame(vm, base), v) {
                Ok(n) => Some(Value::number(n)),
                Err(_) => return Value::EXCEPTION,
            }
        } else {
            None
        };
        let v = number.unwrap_or(v);
        let cacheable = !cfg!(feature = "no-ic") && plain && {
            let shape = (*x.ptr::<Obj>()).shape;
            (*shape).find(atom).is_none()
                && (*shape).keys.len() < ((*shape).inline_cap as usize).min(256)
                && (*shape).extensible
                && !(*shape).is_proto
                && !(*shape).dict
                && atom != rt::ATOM_PROTO
        };
        let before = if x.is_object() { (*x.ptr::<Obj>()).shape } else { core::ptr::null() };
        // The field the object has already, a plain data property in an inline slot (the instance
        // of a class's layout): cached as a write of that slot, proved by the shape itself, with
        // the kind a typed layout gives it.
        let there = if !cfg!(feature = "no-ic") && plain {
            let shape = &*before;
            match shape.find(atom) {
                Some(slot)
                    if !shape.dict
                        && !shape.is_proto
                        && shape.flag(slot) == 0
                        && slot < shape.inline_cap as usize
                        && (slot as u32) <= FIELD_SLOT
                        && atom != rt::ATOM_PROTO =>
                {
                    Some(
                        slot as u32
                            | match crate::structs::kind(before, slot) {
                                Some(crate::vm::Ty::I32) => FIELD_I32,
                                Some(_) => FIELD_F64,
                                None => 0,
                            },
                    )
                }
                _ => None,
            }
        } else {
            None
        };
        let r = def_prop(vm, base, x, atom, v, 0);
        if r != Value::EXCEPTION
            && let Some(word) = there
            && (*x.ptr::<Obj>()).shape as *const crate::rt::Shape == before
        {
            write_shape(pc.add(2), before);
            *pc.add(EPOCH_SET) = word | FIELD_THERE;
            return r;
        }
        if r != Value::EXCEPTION && cacheable {
            let after = (*x.ptr::<Obj>()).shape;
            if (*after).parent as *const crate::rt::Shape == before && !(*after).dict {
                write_shape(pc.add(2), after);
                *pc.add(EPOCH_SET) = (*before).keys.len() as u32;
            }
        }
        r
    }
}

/// `ToKey A B C`: R[A] = ToPropertyKey(R[B]) as a string or a symbol: a computed key is
/// converted when it is evaluated, before the value it names (`{[k]: v}`, a class's `[k]() {}`).
/// C = 1: only an object is converted, a primitive stays as it is (its conversion runs nothing,
/// and an element's number is the faster key): an object pattern's computed key.
#[inline(always)]
pub(super) unsafe fn op_tokey(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let k = *reg(s, b(i));
        let r = if c(i) != 0 && !k.is_object() {
            incref_if_heap(k);
            k
        } else {
            check!(s, to_key(s.vm, s.base, k))
        };
        set(reg(s, a(i)), r);
        next(s)
    }
}

/// ToPropertyKey of `k` as a value (owned): a string or a symbol; `EXCEPTION`.
#[inline(never)]
pub(super) unsafe fn to_key(vm: *mut Vm, base: *mut Value, k: Value) -> Value {
    unsafe {
        // A symbol is a key as it is.
        if k.is_symbol() {
            return k;
        }
        // An object's ToPrimitive may give a symbol.
        match convert::property_key(Js::frame(vm, base), k) {
            Ok(atom) if rt::is_symbol_key(atom) => Value::symbol(atom),
            Ok(atom) => rt::atom_string(atom),
            Err(_) => Value::EXCEPTION,
        }
    }
}

/// `CopyProps A B`: R[B]'s own enumerable properties defined on R[A] (`{...src}`).
#[inline(always)]
pub(super) unsafe fn op_copyprops(s: &mut St, i: u32) -> Ctl {
    unsafe {
        check!(s, copy_props(Js::frame(s.vm, s.base), (*reg(s, a(i))).ptr(), *reg(s, b(i)), &[]));
        next(s)
    }
}

/// `In A B C`: R[A] = R[B] in R[C] (HasProperty; the key converts after the object is checked).
#[inline(always)]
pub(super) unsafe fn op_in(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let r = check!(s, has_key(Js::frame(s.vm, s.base), *reg(s, b(i)), *reg(s, c(i))));
        set(reg(s, a(i)), r);
        next(s)
    }
}

/// `k in o`: a boolean, or `EXCEPTION`.
#[inline(never)]
pub(crate) unsafe fn has_key(js: Js, k: Value, o: Value) -> Value {
    unsafe {
        if !o.is_object() {
            let msg = format!("Cannot use 'in' operator to search for '{}' in {}", describe(k), describe(o));
            return js.type_error(&msg);
        }
        if crate::proxy::is_proxy(o) {
            return crate::proxy::has(js, o, k);
        }
        // An array's element is not a property with an atom.
        if (*o.ptr::<Header>()).kind == KIND_ARRAY
            && let Some(i) = convert::array_index(k)
            && crate::object::array_has(o.ptr::<Array>(), i)
        {
            return Value::TRUE;
        }
        // Nor is a typed array's, and a number that is no index of it is no property at all.
        if let Some(t) = crate::typedarray::as_typed(o)
            && let Some(n) = crate::typedarray::numeric_key(k)
        {
            return Value::bool(n.is_some_and(|i| i < (*t).len));
        }
        match convert::existing_key(js, k) {
            Ok(Some(atom)) => Value::bool(has_property(o.ptr(), atom)),
            Ok(None) => Value::FALSE,
            Err(_) => Value::EXCEPTION,
        }
    }
}

/// `DelProp A B` + atom: R[A] = `delete R[B].name`.
#[inline(always)]
pub(super) unsafe fn op_delprop(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let r = check!(s, delete_named(s.vm, s.base, *reg(s, b(i)), *s.pc.add(1)));
        set(reg(s, a(i)), r);
        s.pc = s.pc.add(2);
        Ctl::Next
    }
}

#[inline(never)]
unsafe fn delete_named(vm: *mut Vm, base: *mut Value, x: Value, atom: u32) -> Value {
    unsafe {
        if crate::proxy::is_proxy(x) {
            return crate::proxy::delete_atom(Js::frame(vm, base), x, atom);
        }
        delete(vm, x, atom)
    }
}

/// `DelElem A B C`: R[A] = `delete R[B][R[C]]`.
#[inline(always)]
pub(super) unsafe fn op_delelem(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let r = check!(s, delete_key(Js::frame(s.vm, s.base), *reg(s, b(i)), *reg(s, c(i))));
        set(reg(s, a(i)), r);
        next(s)
    }
}

/// `delete x[k]`: `TRUE`, or `EXCEPTION` (also what `Cx::delete` does).
#[inline(never)]
pub(crate) unsafe fn delete_key(js: Js, x: Value, k: Value) -> Value {
    unsafe {
        if x == Value::UNDEFINED || x == Value::NULL {
            return js.type_error("Cannot convert undefined or null to object");
        }
        if crate::proxy::is_proxy(x) {
            return crate::proxy::delete(js, x, k);
        }
        match convert::property_key(js, k) {
            Ok(atom) => delete(js.vm, x, atom),
            Err(_) => Value::EXCEPTION,
        }
    }
}

/// `delete x[atom]` (strict mode): `TRUE`, or a TypeError for what cannot be deleted (a string's
/// units and `length`, a constructor's `prototype`). A property no object has is deleted at once.
#[inline(never)]
unsafe fn delete(vm: *mut Vm, x: Value, atom: u32) -> Value {
    unsafe {
        if x == Value::UNDEFINED || x == Value::NULL {
            return (*vm).throw_type_error("Cannot convert undefined or null to object");
        }
        let index = convert::index_of_units(string::Units::Narrow(rt::atom_wtf8(atom)));
        if x.is_string() {
            if atom == ATOM_LENGTH || index.is_some_and(|i| (i as usize) < convert::length(x)) {
                let msg = format!("Cannot delete property '{}' of [object String]", describe_name(atom));
                return (*vm).throw_type_error(&msg);
            }
            return Value::TRUE;
        }
        if !x.is_object() {
            return Value::TRUE;
        }
        let o = x.ptr::<Obj>();
        let kind = (*o).hdr.kind;
        if kind == KIND_ARRAY {
            if atom == ATOM_LENGTH {
                return (*vm).throw_type_error("Cannot delete property 'length' of [object Array]");
            }
            // An element becomes a hole; a sealed array's stays, and a dense array has none.
            if let Some(i) = index {
                let arr = o as *mut Array;
                if crate::dense::kind(arr).is_some() && crate::object::array_has(arr, i) {
                    return crate::dense::hole(vm, arr, &format!("delete index {i}"));
                }
                if crate::object::array_closed(arr) & crate::object::SEALED != 0 && crate::object::array_has(arr, i) {
                    return cannot_delete(vm, x, atom);
                }
                crate::object::array_delete(arr, i);
                return Value::TRUE;
            }
        }
        // A typed array's element cannot be deleted.
        if kind == crate::typedarray::KIND_TYPED
            && let Some(i) = index
            && crate::typedarray::info(x).is_some_and(|(_, len)| (i as usize) < len)
        {
            return cannot_delete(vm, x, atom);
        }
        if is_function_kind(kind) {
            // Read from the function when no slot has them: deleted, the function is told not
            // to answer them any more (`func::forget`).
            if atom == ATOM_LENGTH || atom == ATOM_NAME {
                if let Some(slot) = (*(*o).shape).find(atom) {
                    if (*(*o).shape).flag(slot) & FIXED != 0 {
                        return cannot_delete(vm, x, atom);
                    }
                    delete_slot(o, slot);
                }
                func::forget(o, atom);
                return Value::TRUE;
            }
            // A constructor's `prototype` is not configurable, made yet or not.
            if atom == ATOM_PROTOTYPE
                && ((kind == KIND_NATIVE && (*(o as *mut Native)).prototype != Value::UNDEFINED) || func::is_constructor(x))
            {
                return cannot_delete(vm, x, atom);
            }
        }
        let shape = (*o).shape;
        if let Some(slot) = (*shape).find(atom) {
            if (*shape).flag(slot) & FIXED != 0 {
                return cannot_delete(vm, x, atom);
            }
            delete_slot(o, slot);
        }
        Value::TRUE
    }
}

/// The TypeError of a delete of a property that is not configurable (V8's message: a function
/// by its text, an object by its constructor).
#[cold]
pub(super) unsafe fn cannot_delete(vm: *mut Vm, x: Value, atom: u32) -> Value {
    unsafe {
        let what = if is_function_kind((*x.ptr::<Header>()).kind) { describe(x) } else { crate::property::receiver_tag(x) };
        let msg = format!("Cannot delete property '{}' of {what}", describe_name(atom));
        (*vm).throw_type_error(&msg)
    }
}
