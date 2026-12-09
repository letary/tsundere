//! The guards of inlined code (docs/interpreter.md, "Inlined calls"). The compiler may put a
//! small method's or getter's body in its caller, where a bundler's table (or the compiler itself,
//! `TSUN_INLINE_OWN`) names the function a call or a read reaches; the call or the read as written
//! stays as the slow path. A guard proves at run time that the call or the read would run exactly
//! that function, and then jumps to the inlined body; else it goes on to the call or the read as
//! written, having done nothing:
//!
//! ```text
//! GuardFn A      + F, body     R[A] (the method the call read) is a closure of the module's
//!                              function F
//! GuardGetter A  + atom, cache (shape: 2, slot address: 2, epoch), F, body
//!                              R[A] is an ordinary object whose property `atom` is an accessor,
//!                              its own or up its prototype chain, whose getter is a closure of F
//! ```
//!
//! (The body is after the slow path, which jumps over it: the body's last instruction falls
//! through to what follows the site, with no jump on the path a guard proves.)
//!
//! What the body does with any closure of F is what it does with this one: the compiler inlines
//! only a body that reads no captured variable, so the closures of one function differ in nothing
//! it reads. Neither guard raises, runs code of the program or writes a register.
//!
//! `GuardGetter` finds the accessor as the property read would (`props::get_prop_slow`): an
//! ordinary object (`KIND_OBJECT`) has no property its kind answers without its shape (an array's
//! `length`, a function's `name`, a typed array's elements), so its own properties and then its
//! prototype chain decide. Its own cache holds one shape whose accessor is up the chain, proved as
//! `GetPropGetter`'s is (the receiver's shape and the prototype epoch), and the pair is read from
//! the cached address each time, so a getter replaced in place (`defineProperty` on the
//! prototype) is seen. A receiver of another shape asks the cache the sites of several shapes
//! share (`poly.rs`), whose answers it fills with what it proves, as a read of the property would;
//! failing that, the lookup. An own accessor is looked up each time (no cache).

use super::poly;
use super::props::{EPOCH_GET, cached_shape, cached_slot, write_shape};
use super::{Ctl, St, reg};
use crate::object::{Accessor, Closure, Header, KIND_CLOSURE, KIND_OBJECT, Obj};
use crate::opcode::{Op as O, a, len};
use crate::property::slot_ptr;
use crate::rt;
use crate::value::Value;
use crate::vm::{MODULE_WORDS, Proto};

/// The words of the two guards; the function is the last but one, the body's offset the last.
const GUARD_FN_LEN: usize = len(O::GuardFn);
const GUARD_GETTER_LEN: usize = len(O::GuardGetter);
const _: () = assert!(GUARD_GETTER_LEN == len(O::GetProp) + 2 && EPOCH_GET == 6);

/// The function `F` of the module of the running function (whose constants are `k`).
///
/// # Safety
///
/// `k` is a loaded function's constants; `f` is below its module's functions (the verifier).
#[inline(always)]
unsafe fn module_fn(k: *const Value, f: u32) -> *const Proto {
    unsafe { ((*k.sub(MODULE_WORDS - 1)).0 as *const Proto).add(f as usize) }
}

/// Whether `v` is a closure of the function `p`.
#[inline(always)]
unsafe fn is_closure_of(v: Value, p: *const Proto) -> bool {
    unsafe { v.is_object() && (*v.ptr::<Header>()).kind == KIND_CLOSURE && core::ptr::eq((*v.ptr::<Closure>()).proto, p) }
}

/// The inlined body after a guard of `len` words at `pc` that holds (`hit`: the offset in its last
/// word, from the next instruction), else the next instruction.
#[inline(always)]
unsafe fn go(s: &mut St, hit: bool, len: usize) -> Ctl {
    unsafe {
        s.pc = if hit { s.pc.offset(len as isize + *s.pc.add(len - 1) as i32 as isize) } else { s.pc.add(len) };
    }
    Ctl::Next
}

/// `GuardFn A` + F + body: the body when R[A] is a closure of the module's function F, else on.
#[inline(always)]
pub(super) unsafe fn op_guardfn(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let f = *reg(s, a(i));
        let hit = is_closure_of(f, module_fn(s.k, *s.pc.add(1)));
        go(s, hit, GUARD_FN_LEN)
    }
}

/// `GuardGetter A` + atom, cache, F, body: the body when reading the property of R[A] would call
/// a closure of F as its getter with R[A] as `this`, else on.
#[inline(always)]
pub(super) unsafe fn op_guardgetter(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let hit = guard_getter(s.k, s.pc as *mut u32, *reg(s, a(i)));
        go(s, hit, GUARD_GETTER_LEN)
    }
}

/// `GuardGetter`'s test of the receiver `x` at the instruction `pc` of a function whose constants
/// are `k` (compiled code's too: the instruction is a step there).
///
/// # Safety
///
/// `pc` is a verified `GuardGetter` of that function.
#[inline(always)]
unsafe fn guard_getter(k: *const Value, pc: *mut u32, x: Value) -> bool {
    unsafe {
        let target = module_fn(k, *pc.add(GUARD_GETTER_LEN - 2));
        if x.is_object() {
            let o = x.ptr::<Obj>();
            // The site's own cache: an accessor up the chain, at its address while the epoch holds.
            if (*o).hdr.kind == KIND_OBJECT && core::ptr::eq((*o).shape, cached_shape(pc.add(2))) && *pc.add(EPOCH_GET) == (*rt::rt()).proto_epoch {
                return is_closure_of((*(*cached_slot(pc)).ptr::<Accessor>()).get, target);
            }
        }
        guard_getter_slow(pc, x, target)
    }
}

/// `guard_getter` past its own cache: the shared cache, else the lookup, which fills one of them.
#[inline(never)]
unsafe fn guard_getter_slow(pc: *mut u32, x: Value, target: *const Proto) -> bool {
    unsafe {
        if !x.is_object() || (*x.ptr::<Header>()).kind != KIND_OBJECT {
            return false;
        }
        let o = x.ptr::<Obj>();
        let atom = *pc.add(1);
        let shape = (*o).shape;
        match poly::read_answer(shape, atom) {
            Some(poly::Answer::Getter(pair)) => return is_closure_of((*(*pair).ptr::<Accessor>()).get, target),
            Some(poly::Answer::Data) => return false,
            None => {}
        }
        // Own: an accessor of the receiver's (the shape proves the slot holds a pair). Not cached.
        if let Some(slot) = (*shape).find(atom) {
            if !(*shape).is_accessor(slot) {
                let cap = (*shape).inline_cap as usize;
                // What a read of the property proves: an own data slot.
                if cfg!(feature = "no-ic") {
                } else if slot < cap {
                    poly::fill(shape, atom, poly::GET_INLINE, slot, 0);
                } else {
                    poly::fill(shape, atom, poly::GET_EXTRA, slot - cap, 0);
                }
                return false;
            }
            return is_closure_of((*(*slot_ptr(o, slot)).ptr::<Accessor>()).get, target);
        }
        let mut holder = (*shape).proto;
        while !holder.is_null() {
            let hs = (*holder).shape;
            if let Some(slot) = (*hs).find(atom) {
                let p = slot_ptr(holder, slot);
                let accessor = (*hs).is_accessor(slot);
                let hit = accessor && is_closure_of((*(*p).ptr::<Accessor>()).get, target);
                // (`no-ic` keeps every cache empty: the A/B that prices them.)
                if let Some(epoch) = crate::shape::epoch_for_cache()
                    && !(*shape).dict
                    && !cfg!(feature = "no-ic")
                {
                    let own = cached_shape(pc.add(2));
                    if hit && (own.is_null() || core::ptr::eq(own, shape)) {
                        write_shape(pc.add(2), shape);
                        (pc.add(4) as *mut usize).write_unaligned(p as usize);
                        *pc.add(EPOCH_GET) = epoch;
                    } else {
                        poly::fill(shape, atom, if accessor { poly::GET_GETTER } else { poly::GET_CHAIN }, p as usize, epoch);
                    }
                }
                return hit;
            }
            holder = (*hs).proto;
        }
        false
    }
}
