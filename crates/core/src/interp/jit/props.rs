//! Properties: what compiled code calls when a site's inline forms do not serve, and the
//! accessors it enters as calls.

use super::*;

// ---------------------------------------------------------------------------------------------
// Properties

/// `GetProp*` at `pc` on `x` (borrowed): the value (owned), `EXCEPTION`, or `LEAVE`. The site's own cached
/// forms, the shared cache, else the generic path (`get_prop_slow`, which caches as it goes and
/// runs a getter nested). A getter the site or the shared cache holds (`GetPropGetter`,
/// `poly::GET_GETTER`) is entered as a call is (`accessor`), with no lookup.
pub unsafe extern "C" fn get_prop(vm: *mut Vm, base: *mut Value, pc: *mut u32, x: u64) -> u64 {
    unsafe {
        let x = Value(x);
        if x.is_object() {
            let op = (*pc & 0xff) as u8;
            let o = x.ptr::<Obj>();
            let hit = (*o).shape == crate::interp::props::cached_shape(pc.add(2));
            let v = if hit && op == Op::GetPropOwn as u8 {
                Some(*inline_slots(o as *mut Object).add(c(*pc)))
            } else if hit && op == Op::GetPropExtra as u8 {
                Some(*(*(o as *mut Object)).extra.add(c(*pc)))
            } else if hit && op == Op::GetPropProto as u8 && *pc.add(crate::interp::props::EPOCH_GET) == (*rt::rt()).proto_epoch {
                Some(*crate::interp::props::cached_slot(pc))
            } else if hit && op == Op::GetPropGetter as u8 && *pc.add(crate::interp::props::EPOCH_GET) == (*rt::rt()).proto_epoch {
                let get = (*(*crate::interp::props::cached_slot(pc)).ptr::<crate::object::Accessor>()).get;
                if crate::interp::accessors::enterable(get, 0) {
                    return accessor(vm, base, get, x, None);
                }
                None
            } else if op == Op::GetArrLen as u8 && (*o).hdr.kind == KIND_ARRAY {
                return Value::int((*(o as *mut Array)).len as i32).0;
            } else if op == Op::GetPropPoly as u8 {
                match crate::interp::poly::get_slot(x, *pc.add(1)) {
                    Some(Ok(v)) => return v.0,
                    Some(Err(get)) => return accessor(vm, base, get, x, None),
                    None => None,
                }
            } else {
                None
            };
            if let Some(v) = v {
                incref_if_heap(v);
                return v.0;
            }
        }
        // The generic path runs an inherited getter nested, where the interpreter enters it as a
        // frame: when the native stack is low, the interpreter does it.
        if native_stack_low() {
            return LEAVE;
        }
        crate::interp::props::get_prop_slow(vm, base, pc, x).0
    }
}

/// `GetGlobal A C` at `pc` of the frame at `base` (`base::op_getglobal`): the global's value
/// (owned), or `EXCEPTION` (the ReferenceError of a name not defined, or what a getter on the
/// global object raised), as the handler computes it. Compiled code calls it where a step would
/// build the interpreter's state around the handler and write R[A] for compiled code to read back.
pub unsafe extern "C" fn get_global(vm: *mut Vm, base: *mut Value, pc: *const u32) -> u64 {
    unsafe {
        let cl = (*base.sub(3)).ptr::<Closure>();
        crate::interp::base::get_global(vm, base, (*cl).k, *pc.add(1), c(*pc) != 0).0
    }
}

/// What `get_prop` and `set_prop` return when they did nothing because the native stack is low:
/// compiled code leaves to the interpreter at the instruction (see `call`). A pattern of the special
/// tag no value has.
pub const LEAVE: u64 = Value::EXCEPTION.bits() + 2;

/// `SetProp*` at `pc`: `x.name = v` (both borrowed): `UNDEFINED`, `EXCEPTION`, or `LEAVE`. The site's own
/// cached forms, the shared cache, else the generic path (a setter runs nested). A setter the site
/// or the shared cache holds (`SetPropSetter`, `poly::SET_SETTER`) is entered as a call is
/// (`accessor`), with no lookup.
pub unsafe extern "C" fn set_prop(vm: *mut Vm, base: *mut Value, pc: *mut u32, x: u64, v: u64) -> u64 {
    unsafe {
        let (x, v) = (Value(x), Value(v));
        if x.is_object() {
            let op = (*pc & 0xff) as u8;
            let o = x.ptr::<Object>();
            let shape = (*o).obj.shape;
            let cached = crate::interp::props::cached_shape(pc.add(2));
            if shape == cached && op == Op::SetPropOwn as u8 {
                incref_if_heap(v);
                set(inline_slots(o).add(c(*pc)), v);
                return Value::UNDEFINED.0;
            }
            if shape == cached && op == Op::SetPropExtra as u8 {
                incref_if_heap(v);
                set((*o).extra.add(c(*pc)), v);
                return Value::UNDEFINED.0;
            }
            if shape == cached && op == Op::SetPropNum as u8 {
                let kind = if *pc.add(crate::interp::props::EPOCH_SET) == 0 { Ty::F64 } else { Ty::I32 };
                if let Some(n) = crate::structs::value_of_kind(kind, v) {
                    *inline_slots(o).add(c(*pc)) = n;
                    return Value::UNDEFINED.0;
                }
            }
            if op == Op::SetPropAdd as u8
                && shape == (*cached).parent as *const rt::Shape
                && *pc.add(crate::interp::props::EPOCH_SET) == (*rt::rt()).proto_epoch
            {
                incref_if_heap(v);
                *inline_slots(o).add(c(*pc)) = v;
                (*o).obj.shape = cached;
                return Value::UNDEFINED.0;
            }
            if shape == cached && op == Op::SetPropSetter as u8 && *pc.add(crate::interp::props::EPOCH_SET) == (*rt::rt()).proto_epoch {
                let setter = (*(*crate::interp::props::cached_slot(pc)).ptr::<crate::object::Accessor>()).set;
                if crate::interp::accessors::enterable(setter, 1) {
                    return setter_result(accessor(vm, base, setter, x, Some(v)));
                }
            }
            if op == Op::SetPropPoly as u8 {
                match crate::interp::poly::set_slot(x, *pc.add(1), v) {
                    Some(Ok(())) => return Value::UNDEFINED.0,
                    Some(Err(setter)) => return setter_result(accessor(vm, base, setter, x, Some(v))),
                    None => {}
                }
            }
        }
        if native_stack_low() {
            return LEAVE;
        }
        crate::interp::props::set_prop_slow(vm, base, pc, x, v).0
    }
}

/// An inherited getter or setter `f` (a closure `accessors::enterable` with its arguments) that a
/// property instruction of compiled code meets, entered as `call` enters a callee: on a frame
/// above the registers of the frame at `base` (as the interpreter's accessor frame is, but with
/// no slot for the instruction: it returns to `JIT_RET`), its compiled code called at once or the
/// interpreter run nested on it, with `this` and at most one argument (both borrowed). What it
/// returns (owned), `EXCEPTION` (pending; its frame is gone, as after a call), or `LEAVE` when the
/// native stack is low (nothing done: the interpreter enters it as a frame). The generic path it
/// stands for found the accessor by a lookup and called it through a native's nested call.
#[inline(never)]
pub(super) unsafe fn accessor(vm: *mut Vm, base: *mut Value, f: Value, this: Value, arg: Option<Value>) -> u64 {
    unsafe {
        if native_stack_low() {
            return LEAVE;
        }
        let fp = base.add((*(*base.sub(3)).ptr::<Closure>()).obj.hdr.b as usize);
        // The whole frame (the callee, the links, its registers, which cover `this` and the
        // argument), tested before anything is written above this frame's registers, as the
        // interpreter's accessor frame tests it: `enter` tests the same, but what is written by then
        // would be left with its counts.
        let nregs = (*f.ptr::<Closure>()).obj.hdr.b as usize;
        if fp as usize + (3 + nregs) * size_of::<Value>() > (*vm).stack_end as usize {
            crate::interp::calls::stack_overflow(vm);
            return Value::EXCEPTION.0;
        }
        crate::object::incref(f);
        set(fp, f);
        incref_if_heap(this);
        set(fp.add(3), this);
        let nargs = match arg {
            Some(v) => {
                incref_if_heap(v);
                set(fp.add(4), v);
                1
            }
            None => 0,
        };
        if enter(vm, base, fp, nargs) == CALL_THREW {
            return Value::EXCEPTION.0;
        }
        // The result is in the callee slot, which the callee's return left holding nothing else.
        let r = *fp;
        *fp = Value::UNDEFINED;
        r.0
    }
}

/// What `set_prop` answers for a setter `accessor` called: its result dropped.
#[inline(always)]
pub(super) unsafe fn setter_result(r: u64) -> u64 {
    unsafe {
        if r == Value::EXCEPTION.0 || r == LEAVE {
            return r;
        }
        crate::object::decref_if_heap(Value(r));
        Value::UNDEFINED.0
    }
}
