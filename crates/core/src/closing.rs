//! What changes a whole object's shape at the program's request: closing it (`preventExtensions`,
//! `seal`, `freeze`, and the tests TestIntegrityLevel makes: `shape.rs`, "Closed objects") and
//! [[SetPrototypeOf]] (`shape.rs`, "Prototypes changed"); and OrdinaryObjectCreate. A function is
//! closed with its `length`, `name` and `prototype` as slots (`descriptor.rs`). A proxy is its
//! target here, with no trap (`proxy.rs`).

use crate::descriptor::{indexed_len, make_function_slots, make_lazy_prototype};
use crate::func;
use crate::js::Js;
use crate::object::{Header, KIND_ARRAY, Obj, decref, incref, is_function_kind};
use crate::property::{dict_changed, reshape};
use crate::proxy::target_of;
use crate::rt::{self, Integrity, Shape};
use crate::shape::TOMBSTONE;
use crate::typedarray::KIND_TYPED;
use crate::value::Value;

/// SetIntegrityLevel(x, level) and [[PreventExtensions]]: `Ok` (a primitive is left as it is), or
/// `Err` with V8's TypeError raised (a typed array with elements cannot be sealed or frozen).
/// An array's elements are closed by its header's bits, its named properties by its shape.
pub(crate) unsafe fn close(js: Js, x: Value, level: Integrity) -> Result<(), ()> {
    unsafe {
        let x = target_of(x);
        if !x.is_object() {
            return Ok(());
        }
        let o = x.ptr::<Obj>();
        let kind = (*o).hdr.kind;
        // An array's elements are closed by bits of its header (`object::NO_ADD` ...), which
        // every element write asks; its named properties by its shape, as any object's.
        if kind == KIND_ARRAY {
            use crate::object::{NO_ADD, READ_ONLY, SEALED};
            let bits = match level {
                Integrity::NoAdds => NO_ADD,
                Integrity::Sealed => NO_ADD | SEALED,
                Integrity::Frozen => NO_ADD | SEALED | READ_ONLY,
            };
            crate::object::close_array(o as *mut crate::object::Array, bits);
        }
        if is_function_kind(kind) {
            make_function_slots(o);
        }
        // A typed array's elements cannot be sealed or frozen: V8 closes the rest, then refuses,
        // unless the object counted as closed already (one that is not extensible counts as
        // sealed: `is_closed`).
        let refuse = kind == KIND_TYPED && level != Integrity::NoAdds && indexed_len(o).unwrap_or(0) > 0 && !is_closed(x, level);
        let shape = (*o).shape as *mut Shape;
        if (*shape).dict {
            (*shape).dict_restrict(level);
            dict_changed(shape);
        } else {
            let s = Shape::restrict(shape, level);
            if s != shape {
                reshape(o, s);
            }
        }
        if refuse {
            let verb = if level == Integrity::Frozen { "freeze" } else { "seal" };
            js.type_error(&format!("Cannot {verb} array buffer views with elements"));
            return Err(());
        }
        Ok(())
    }
}

/// `Object.freeze` of a plain object no program has seen yet (a struct class's prototype:
/// `ClassClose`): its shape closed, nothing else to do or refuse.
pub(crate) unsafe fn freeze_plain(o: *mut Obj) {
    unsafe {
        let shape = (*o).shape as *mut Shape;
        if (*shape).dict {
            (*shape).dict_restrict(Integrity::Frozen);
            dict_changed(shape);
        } else {
            let s = Shape::restrict(shape, Integrity::Frozen);
            if s != shape {
                reshape(o, s);
            }
        }
    }
}

/// TestIntegrityLevel(x, level), and (`NoAdds`) the negation of [[IsExtensible]]: a primitive
/// is closed to every level; a typed array's elements count as sealed, never as frozen (V8's
/// answers).
pub(crate) unsafe fn is_closed(x: Value, level: Integrity) -> bool {
    unsafe {
        let x = target_of(x);
        if !x.is_object() {
            return true;
        }
        let o = x.ptr::<Obj>();
        let shape = (*o).shape;
        if (*shape).extensible {
            return false;
        }
        if level == Integrity::NoAdds {
            return true;
        }
        if (*o).hdr.kind == KIND_ARRAY {
            use crate::object::{READ_ONLY, SEALED};
            let a = o as *const crate::object::Array;
            let bits = crate::object::array_closed(a);
            // An array with no element has none to delete or write. (Its `length` is still
            // writable until it is frozen, which by the letter makes it not frozen; V8 answers
            // by the elements alone, and so does this.)
            let empty = (*a).len == (*a).holes;
            if !(empty || bits & SEALED != 0) || (level == Integrity::Frozen && !(empty || bits & READ_ONLY != 0)) {
                return false;
            }
        } else if level == Integrity::Frozen && indexed_len(o).unwrap_or(0) > 0 {
            return false;
        }
        // A closed function's `length` and `name` are slots (`close`).
        let s = &*shape;
        s.keys.iter().enumerate().all(|(i, &k)| k == TOMBSTONE || rt::is_internal_key(k) || level.flags(k, s.flag(i)) == s.flag(i))
    }
}

// ---------------------------------------------------------------------------------------------
// [[SetPrototypeOf]] and OrdinaryObjectCreate

/// Why [[SetPrototypeOf]] refused (V8's TypeError for each).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ProtoRefused {
    NotExtensible,
    /// The new prototype has the object on its chain.
    Cycle,
    /// `Object.prototype`, whose prototype stays null.
    Immutable,
}

/// [[SetPrototypeOf]](x, proto): `x` (an object; a proxy's target) moves to the same layout over
/// the root of `proto` (an object or null), its count on the old prototype, when its shape held
/// one, moved to the new one when that is not one of the realm's (`shape.rs`, "Prototypes
/// changed"). `None` once done.
pub(crate) unsafe fn set_prototype(x: Value, proto: Value) -> Option<ProtoRefused> {
    unsafe {
        let o = target_of(x).ptr::<Obj>();
        let new = if proto.is_object() { proto.ptr::<Obj>() } else { core::ptr::null_mut() };
        let shape = (*o).shape as *mut Shape;
        let old = (*shape).proto;
        if new == old {
            return None;
        }
        if o == (*rt::rt()).object_proto {
            return Some(ProtoRefused::Immutable);
        }
        if !(*shape).extensible {
            return Some(ProtoRefused::NotExtensible);
        }
        // A proxy on the chain ends the walk, as it ends a lookup (`proxy.rs`).
        let mut p = new;
        while !p.is_null() {
            if p == o {
                return Some(ProtoRefused::Cycle);
            }
            p = (*(*p).shape).proto;
        }
        // A constructor's `prototype`, made on first need when a lookup finds nothing up the
        // chain, is made now: a chain through another function would find that one's. The
        // object's shape is read again after it.
        make_lazy_prototype(o);
        let shape = (*o).shape as *mut Shape;
        let counted = !new.is_null() && !crate::realm::is_prototype(new);
        if counted {
            incref(Value::object(new as *const Header));
        }
        let was_counted = (*shape).counted;
        if (*shape).dict {
            (*shape).dict_rebase(new, counted);
            dict_changed(shape);
        } else {
            reshape(o, crate::shape::rebased(shape, new, counted));
        }
        if was_counted {
            decref(Value::object(old as *const Header));
        }
        None
    }
}

/// OrdinaryObjectCreate(proto) (`Object.create`): a plain object with no properties whose
/// prototype is `proto` (an object or null), counted when it is not one of the realm's. Owned.
pub(crate) unsafe fn object_with_prototype(proto: Value) -> Value {
    unsafe {
        if proto.is_object() && crate::realm::is_prototype(proto.ptr()) {
            return crate::realm::new_instance(proto);
        }
        func::new_object(proto, crate::realm::INSTANCE_SLOTS)
    }
}
