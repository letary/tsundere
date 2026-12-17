//! The opcodes of classes and constructors: making a class (`Class`), what a constructor's frame
//! knows (`LoadCallee`, `NewTarget`), `this` in a derived constructor (`CheckThis`, `DerivedRet`),
//! `super.x` (`GetSuper`), the base of a `super` reference that is written with the read and the
//! write through it (`SuperBase`, `GetRecv`, `SetRecv`), and a base class's constant fields
//! defined at once (`InitFields`).
//!
//! A class is a constructor closure (`Proto::flags` say what kind: `func.rs`) with a prototype
//! object, both made at once: `Class` gives the closure its parent (its shape's prototype, which
//! is what `super(...)` calls and what static members are inherited from), makes the prototype
//! (inheriting from the parent's `prototype`) and links the two. The compiler then defines the
//! methods (`DefProp`, `define.rs`).
//!
//! A derived constructor starts with `this` undefined, which is how "not initialised yet" is
//! told apart: `super(...)` (a `New` of the parent with this frame's new target) gives it a value,
//! and the compiler checks it where JS does.

use super::{Ctl, St, branch, next, reg, set};
use crate::error::Kind;
use crate::func::{self, CLASS};
use crate::js::Js;
use crate::object::{Closure, Header, Obj, decref_if_heap, incref_if_heap};
use crate::opcode::{a, b, c};
use crate::property::read_slot;
use crate::rt::{self, ATOM_PROTOTYPE};
use crate::string::convert;
use crate::value::Value;
use crate::vm::{Proto, Vm};

/// The running function (the frame's callee slot).
#[inline(always)]
unsafe fn callee(s: &St) -> Value {
    unsafe { *s.base.sub(3) }
}

/// The prototype of an object (borrowed), null as a value.
#[inline(always)]
unsafe fn proto_of(o: Value) -> Value {
    unsafe {
        let p = (*(*o.ptr::<Obj>()).shape).proto;
        if p.is_null() { Value::NULL } else { Value::object(p as *const Header) }
    }
}

/// `LoadCallee A C`: R[A] = the running function (C = 0: a named function expression's own
/// name), or its prototype (C = 1: the parent class `super(...)` constructs).
#[inline(always)]
pub(super) unsafe fn op_loadcallee(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let f = callee(s);
        let v = if c(i) == 0 { f } else { proto_of(f) };
        incref_if_heap(v);
        set(reg(s, a(i)), v);
        next(s)
    }
}

/// `NewTarget A C`: R[A] = the new target `New` handed to this frame (undefined when it was
/// called without `new`): the first instruction of a function that reads `new.target` and of every
/// class constructor. C = 1 (a class): a call without `new` is a TypeError.
#[inline(always)]
pub(super) unsafe fn op_newtarget(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let nt = core::mem::replace(&mut (*s.vm).new_target, Value::UNDEFINED);
        if nt == Value::UNDEFINED && c(i) != 0 {
            check!(s, class_without_new(s.vm, callee(s)));
        }
        set(reg(s, a(i)), nt);
        next(s)
    }
}

#[cold]
#[inline(never)]
unsafe fn class_without_new(vm: *mut Vm, f: Value) -> Value {
    unsafe {
        let name = func::function_name(f.ptr());
        let msg = format!("Class constructor {} cannot be invoked without 'new'", convert::display(name));
        decref_if_heap(name);
        (*vm).throw_type_error(&msg)
    }
}

const BEFORE_SUPER: &str = "Must call super constructor in derived class before accessing 'this' or returning from derived constructor";

/// `CheckThis A C`: `this` (R[A]) in a derived constructor. C = 0: it must be bound (a read of
/// `this`); C = 1: it must not be (a second `super(...)`). Both raise a ReferenceError.
#[inline(always)]
pub(super) unsafe fn op_checkthis(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let unbound = *reg(s, a(i)) == Value::UNDEFINED;
        if unbound != (c(i) != 0) {
            let msg = if c(i) == 0 { BEFORE_SUPER } else { "Super constructor may only be called once" };
            (*s.vm).throw_error(Kind::Reference, msg);
            return super::throw::throw(s);
        }
        next(s)
    }
}

/// `DerivedRet A B C`: the value a derived constructor returns, in R[A] before its `Ret`: an object
/// as it is, undefined as `this` (R[B], or the captured variable R[B] holds when C = 1: its value
/// or its cell's, `base::variable_at`), which must be bound; anything else is a TypeError.
#[inline(always)]
pub(super) unsafe fn op_derivedret(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let v = *reg(s, a(i));
        if !v.is_object() {
            let this = if c(i) != 0 { *super::base::variable_at(reg(s, b(i))) } else { *reg(s, b(i)) };
            if v != Value::UNDEFINED {
                (*s.vm).throw_type_error("Derived constructors may only return object or undefined");
                return super::throw::throw(s);
            }
            if this == Value::UNDEFINED {
                (*s.vm).throw_error(Kind::Reference, BEFORE_SUPER);
                return super::throw::throw(s);
            }
            incref_if_heap(this);
            set(reg(s, a(i)), this);
        }
        next(s)
    }
}

/// `GetSuper A B C` + key: R[A] = the property of the prototype of the home object R[B] (the
/// class's prototype for a method, the class for a static one), read with `this` (R[C]) as the
/// receiver: `super.x`. The key word is an atom, or the register of a computed key (`super[k]`,
/// already a property key) with the top bit set.
#[inline(always)]
pub(super) unsafe fn op_getsuper(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let key = *s.pc.add(1);
        let k = if key & SUPER_KEY_REG != 0 { *reg(s, (key & 0xff) as usize) } else { Value::UNDEFINED };
        let r = check!(s, get_super(s.vm, s.base, *reg(s, b(i)), *reg(s, c(i)), key, k));
        set(reg(s, a(i)), r);
        s.pc = s.pc.add(2);
        Ctl::Next
    }
}

/// The key word of `GetSuper` holds a register (`super[k]`).
pub const SUPER_KEY_REG: u32 = 1 << 31;

/// The base is the home object's prototype, taken before the key converts (MakeSuperPropertyReference,
/// then GetValue: ECMA-262 13.3.7.3, 6.2.5.5); a base that is null is a TypeError there.
#[inline(never)]
unsafe fn get_super(vm: *mut Vm, base: *mut Value, home: Value, this: Value, key: u32, k: Value) -> Value {
    unsafe {
        let js = Js::frame(vm, base);
        // The home object comes from a binding of the class's or the literal's (`%home`): tested
        // here, the verifier cannot prove what a captured variable holds.
        let p = if home.is_object() { proto_of(home) } else { Value::UNDEFINED };
        if !p.is_object() {
            return super_base_error(vm, p, key, k, "read", "reading");
        }
        if key & SUPER_KEY_REG == 0 {
            return match crate::object::lookup(p.ptr(), key) {
                Some((holder, slot)) => read_slot(js, holder, slot, this),
                None => Value::UNDEFINED,
            };
        }
        // The conversion can run JS that changes the home object's prototype: the base is held.
        incref_if_heap(p);
        let r = match convert::property_key(js, k) {
            Ok(atom) => match crate::object::lookup(p.ptr(), atom) {
                Some((holder, slot)) => read_slot(js, holder, slot, this),
                None => Value::UNDEFINED,
            },
            Err(_) => Value::EXCEPTION,
        };
        decref_if_heap(p);
        r
    }
}

/// The TypeError of a `super` reference whose base is not an object (the home object has no
/// prototype): ToObject in GetValue / PutValue, before the key converts. V8's message.
#[cold]
#[inline(never)]
unsafe fn super_base_error(vm: *mut Vm, p: Value, key: u32, k: Value, verb: &str, doing: &str) -> Value {
    unsafe {
        let name = if key & SUPER_KEY_REG != 0 { crate::error::describe(k) } else { crate::error::describe_name(key) };
        let msg = format!("Cannot {verb} properties of {} ({doing} '{name}')", crate::error::describe(p));
        (*vm).throw_type_error(&msg)
    }
}

/// `SuperBase A B`: R[A] = the prototype of R[B] (null when it has none), read now: the base of a
/// `super` reference that is written (GetSuperBase, from the home object), and the parent
/// `super(...)` constructs from an arrow function, where the running function is not the
/// constructor (GetSuperConstructor, from `%shome`). R[B] comes from a binding of the class's or
/// the object literal's: anything but an object gives undefined.
#[cfg_attr(tail_dispatch, inline(always))]
#[cfg_attr(not(tail_dispatch), inline(never))]
pub(super) unsafe fn op_superbase(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let o = *reg(s, b(i));
        let v = if o.is_object() { proto_of(o) } else { Value::UNDEFINED };
        incref_if_heap(v);
        set(reg(s, a(i)), v);
        next(s)
    }
}

/// The key of `GetRecv` / `SetRecv` as a property key (owned): the atom's string, or the key
/// register's value converted (ToPropertyKey, which can run JS); `EXCEPTION`.
fn recv_key(js: Js, key: u32, k: Value) -> Value {
    if key & SUPER_KEY_REG == 0 {
        return rt::atom_string(key);
    }
    if k.is_symbol() {
        return k;
    }
    match convert::property_key(js, k) {
        Ok(atom) if rt::is_symbol_key(atom) => Value::symbol(atom),
        Ok(atom) => rt::atom_string(atom),
        Err(_) => Value::EXCEPTION,
    }
}

/// `GetRecv A B C` + key: R[A] = R[B].[[Get]](key, R[C]): the read of a `super` reference whose
/// base R[B] (`SuperBase`) was taken when the reference was made, with `this` (R[C]) as the
/// receiver (GetValue, ECMA-262 6.2.5.5): an assignment's read. The key word is `GetSuper`'s; a
/// key register gets the key converted, which the reference keeps for the write (`SetRecv`
/// converts nothing again).
#[cfg_attr(tail_dispatch, inline(always))]
#[cfg_attr(not(tail_dispatch), inline(never))]
pub(super) unsafe fn op_getrecv(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let key = *s.pc.add(1);
        let kr = if key & SUPER_KEY_REG != 0 { reg(s, (key & 0xff) as usize) } else { core::ptr::null_mut() };
        let r = check!(s, get_recv(s.vm, s.base, *reg(s, b(i)), *reg(s, c(i)), key, kr));
        set(reg(s, a(i)), r);
        s.pc = s.pc.add(2);
        Ctl::Next
    }
}

/// `kr`: the key register, or null for an atom.
#[inline(never)]
unsafe fn get_recv(vm: *mut Vm, base: *mut Value, o: Value, this: Value, key: u32, kr: *mut Value) -> Value {
    unsafe {
        let k = if kr.is_null() { Value::UNDEFINED } else { *kr };
        if !o.is_object() {
            return super_base_error(vm, o, key, k, "read", "reading");
        }
        let js = Js::frame(vm, base);
        incref_if_heap(o);
        let pk = recv_key(js, key, k);
        let r = if pk == Value::EXCEPTION { pk } else { crate::interp::get_with_receiver(js, o, pk, this) };
        if r != Value::EXCEPTION && !kr.is_null() {
            set(kr, pk);
        } else {
            decref_if_heap(pk);
        }
        decref_if_heap(o);
        r
    }
}

/// `SetRecv A B C` + key: R[A].[[Set]](key, R[C], R[B]): the write of a `super` reference whose
/// base R[A] was taken when the reference was made, with `this` (R[B]) as the receiver (PutValue,
/// ECMA-262 6.2.5.6; OrdinarySet: `descriptor::set_with_receiver`). A write refused is a TypeError
/// (strict code). The key word is `GetSuper`'s.
#[cfg_attr(tail_dispatch, inline(always))]
#[cfg_attr(not(tail_dispatch), inline(never))]
pub(super) unsafe fn op_setrecv(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let key = *s.pc.add(1);
        let k = if key & SUPER_KEY_REG != 0 { *reg(s, (key & 0xff) as usize) } else { Value::UNDEFINED };
        check!(s, set_recv(s.vm, s.base, *reg(s, a(i)), *reg(s, b(i)), *reg(s, c(i)), key, k));
        s.pc = s.pc.add(2);
        Ctl::Next
    }
}

#[inline(never)]
unsafe fn set_recv(vm: *mut Vm, base: *mut Value, o: Value, this: Value, v: Value, key: u32, k: Value) -> Value {
    unsafe {
        if !o.is_object() {
            return super_base_error(vm, o, key, k, "set", "setting");
        }
        let js = Js::frame(vm, base);
        incref_if_heap(o);
        let pk = recv_key(js, key, k);
        let r = if pk == Value::EXCEPTION {
            pk
        } else {
            match crate::descriptor::set_with_receiver(js, o, pk, v, this) {
                Ok(true) => Value::UNDEFINED,
                Ok(false) => {
                    let msg = format!("Cannot assign to read only property '{}' of {}", crate::error::describe(pk), crate::error::describe(this));
                    (*vm).throw_type_error(&msg)
                }
                Err(_) => Value::EXCEPTION,
            }
        };
        decref_if_heap(pk);
        decref_if_heap(o);
        r
    }
}

/// `Class A B C` + aux: makes the class whose constructor is the closure R[A] (just made). aux bit
/// 0: it has a heritage, R[B]; bits 8..: how many properties its instances get (`Proto::inst_slots`,
/// the parent's added). C: how many members its prototype gets (its inline capacity). The
/// prototype is put in R[A + 1].
#[inline(always)]
pub(super) unsafe fn op_class(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let aux = *s.pc.add(1);
        let heritage = if aux & 1 != 0 { Some(*reg(s, b(i))) } else { None };
        let p = check!(s, make_class(s.vm, s.base, *reg(s, a(i)), heritage, c(i) as u32, (aux >> 8) as u8));
        set(reg(s, a(i) + 1), p);
        s.pc = s.pc.add(2);
        Ctl::Next
    }
}

/// ClassDefinitionEvaluation's objects: the constructor's parent and the prototype's (null for
/// `extends null`; `Function.prototype` and `Object.prototype` without `extends`), checked as JS
/// checks them. The prototype (owned), or `EXCEPTION`.
#[inline(never)]
unsafe fn make_class(vm: *mut Vm, base: *mut Value, f: Value, heritage: Option<Value>, members: u32, own_slots: u8) -> Value {
    unsafe {
        let fo = f.ptr::<Obj>();
        let mut parent_slots = 0;
        // Without a heritage, and for `extends null`, the constructor keeps the shape it was made
        // with, which inherits from `Function.prototype`; the prototype inherits from
        // `Object.prototype` (`plain_object`) or from nothing.
        let proto_parent = match heritage {
            None => Value::UNDEFINED,
            Some(Value::NULL) => Value::NULL,
            Some(h) => {
                if !func::is_constructor(h) {
                    let msg = format!("Class extends value {} is not a constructor or null", crate::error::describe(h));
                    return (*vm).throw_type_error(&msg);
                }
                let pp = crate::interp::get_atom(Js::frame(vm, base), h, ATOM_PROTOTYPE);
                if pp == Value::EXCEPTION {
                    return pp;
                }
                if !pp.is_object() && pp != Value::NULL {
                    let msg = format!("Class extends value does not have valid prototype property {}", crate::error::describe(pp));
                    decref_if_heap(pp);
                    return (*vm).throw_type_error(&msg);
                }
                // The constructor inherits from its parent (statics, `super(...)`); a closure that was
                // just made has no properties, so it moves to the parent's empty function shape.
                incref_if_heap(h);
                (*fo).shape = rt::function_root(h.ptr(), true);
                if (*h.ptr::<Header>()).kind == crate::object::KIND_CLOSURE {
                    parent_slots = (*(*h.ptr::<Closure>()).proto).inst_slots;
                }
                pp
            }
        };
        let proto = (*f.ptr::<Closure>()).proto as *mut Proto;
        (*proto).inst_slots = own_slots.saturating_add(parent_slots);
        debug_assert!(func::flags(fo) & CLASS != 0);
        let p = if proto_parent == Value::UNDEFINED {
            func::plain_object(members.max(1))
        } else {
            func::new_object(proto_parent, members.max(1))
        };
        decref_if_heap(proto_parent);
        func::link_prototype(fo, p);
        p
    }
}

const _: () = assert!(crate::opcode::len(crate::opcode::Op::InitFields) == super::JUMP_WORDS);

/// `InitFields A` + AUX: the instance fields of the running constructor's class defined on R[A]
/// (`this`) at once (docs/objects.md, "Class layouts"): when R[A] is a plain object whose shape is
/// the instance shape the constructor's `new` caches (`Proto::inst_shape`) and that shape is the
/// layout of exactly the class's fields (`Proto::inst_whole`), each of its slots takes its field's
/// value (`Proto::layout_values`) and the jump skips the field definitions; else nothing happens
/// and they run. The compiler puts it before the definitions of a base class whose initialisers
/// are all constants of no heap value (not a string's, whose layout value is a placeholder:
/// `Proto::layout_values`), and nothing else. It does what they would: each field is a plain data
/// property of the object already, which a definition writes (a typed one's value a number of
/// its kind, as the definition converts it); a name the constructor only assigns has undefined in
/// its slot, as the object `new` just made has (no code saw it yet). No code runs, nothing raises.
#[inline(always)]
pub(super) unsafe fn op_initfields(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let p = (*callee(s).ptr::<Closure>()).proto;
        branch(s, init_fields(p, *reg(s, a(i))))
    }
}

/// `InitFields`'s work on `x` for the constructor `p` (see `op_initfields`): whether it wrote the
/// fields.
///
/// # Safety
///
/// `p` is the running function's, verified: a base class's constructor with its `layout_values`.
#[inline(always)]
pub(crate) unsafe fn init_fields(p: *const Proto, x: Value) -> bool {
    unsafe {
        if !x.is_object() || (*x.ptr::<Header>()).kind != crate::object::KIND_OBJECT {
            return false;
        }
        let o = x.ptr::<crate::object::Object>();
        if (*o).obj.shape != (*p).inst_shape as *const _ || (*p).inst_whole == 0 {
            return false;
        }
        let slots = crate::object::inline_slots(o);
        for (j, v) in (*p).layout_values.iter().enumerate() {
            // No heap value: nothing to count.
            let old = *slots.add(j);
            *slots.add(j) = *v;
            decref_if_heap(old);
        }
        true
    }
}
