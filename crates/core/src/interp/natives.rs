//! The interpreter's side of the native contract (native.rs): calling a native function, and
//! property access by a name or an index for `Cx`. The property entry points are the opcodes'
//! generic paths (`props.rs`, `elems.rs`) entered with a key the native has as Rust data, so a
//! property read or write means the same from a builtin as from the source.

use super::elems::{absent, get_elem_slow, set_elem_slow};
use super::props::{get_named, get_primitive, set_other};
use crate::error::describe;
use crate::js::Js;
use crate::native::{Args, Cx, Handle, NativeFn};
use crate::object::{Array, Header, KIND_ARRAY, Obj, lookup};
use crate::realm;
use crate::rt;
use crate::string::{self, convert};
use crate::value::Value;
use crate::vm::Vm;

/// Calls a native function on the window whose `this` is at `this`, with `nargs` arguments after
/// it: its result (owned), or `EXCEPTION`. The one place a native is called: the VM records where
/// the call's arguments end for `Cx` (`new` also sets the new target, see `calls::construct`), the frame's
/// registers are lent to the native as handles (they stay in the frame, which owns them until the
/// call returns), and its `Err(Throw)` becomes the sentinel the opcode tests. `Result<Handle,
/// Throw>` has the bits of that sentinel (`Handle`'s niche), so the conversion compiles to nothing
/// and this is a tail jump. The caller loads the function: with the `Native` passed instead,
/// `op_call` spilled `pc` on every JS call (`fib` +3%).
#[inline(never)]
pub(crate) unsafe fn call_native(vm: *mut Vm, f: NativeFn, this: *mut Value, nargs: usize) -> Value {
    unsafe {
        let args = this.add(1);
        (*vm).native.top = args.add(nargs);
        #[cfg(feature = "profile")]
        crate::profile::count(&crate::profile::NATIVE);
        #[cfg(feature = "stats")]
        crate::gc::stress(vm);
        // Measuring build: the callee is three below `this` in a call's window; elsewhere unknown.
        #[cfg(feature = "profile")]
        let (tag, saved) = {
            let mut tag = crate::profile::T_FN | f as usize as u64;
            let lo = (*vm).stack_lo();
            if this as usize >= lo.0 + 24 && (this as usize) < lo.1 {
                let c = *this.sub(3);
                if c.is_object() && (*c.ptr::<Header>()).kind == crate::object::KIND_NATIVE {
                    let n = c.ptr::<crate::object::Native>();
                    if (*n).f as usize == f as usize {
                        tag = if (*n).host.is_null() { crate::profile::T_BUILTIN } else { crate::profile::T_HOST } | n as u64;
                    }
                }
            }
            (tag, crate::profile::native_begin(tag))
        };
        let r = match f(Cx::of(vm), Handle::borrow(this), Args::borrow(args, nargs)) {
            Ok(v) => v.into_raw(),
            Err(_) => Value::EXCEPTION,
        };
        #[cfg(feature = "profile")]
        crate::profile::native_end(vm, tag, saved);
        r
    }
}

// ---------------------------------------------------------------------------------------------
// Keys given by name or by index

/// The index an atom names, when it is a canonical array index ("0", "12"): `x["0"]` in the
/// source compiles to element access, and so does a builtin's `get(x, "0")`.
pub(super) fn atom_index(atom: u32) -> Option<u32> {
    convert::index_of_units(string::Units::Narrow(rt::atom_wtf8(atom)))
}

/// `x[name]` for a name given as text, any receiver: an owned value, or `EXCEPTION`. The name is
/// looked up, not interned (`rt::find_wtf8`): one that never was is on no object.
pub(crate) unsafe fn get_str(js: Js, x: Value, name: &str) -> Value {
    unsafe {
        if let Some(n) = convert::index_of_units(string::Units::Narrow(name.as_bytes())) {
            return get_elem_slow(js, x, Value::integer(n as i64));
        }
        match rt::find_wtf8(name.as_bytes()) {
            Some(atom) => get_atom(js, x, atom),
            None if x == Value::UNDEFINED || x == Value::NULL => {
                let msg = format!("Cannot read properties of {} (reading '{}')", describe(x), name);
                js.type_error(&msg)
            }
            None => absent(x),
        }
    }
}

/// `x[name]`, any receiver: an owned value, or `EXCEPTION` (a getter can raise).
pub(crate) unsafe fn get_atom(js: Js, x: Value, atom: u32) -> Value {
    unsafe {
        if let Some(n) = atom_index(atom) {
            return get_elem_slow(js, x, Value::integer(n as i64));
        }
        if x.is_object() { get_named(js, x.ptr(), atom, x) } else { get_primitive(js, x, atom) }
    }
}

/// `x[key]` (a property key, borrowed) read for `receiver`, what a getter gets as `this`
/// (`Reflect.get`): owned, or `EXCEPTION`. An index of an array, a string or a typed array is
/// its element; a proxy's `get` trap is given the receiver.
pub(crate) unsafe fn get_with_receiver(js: Js, x: Value, key: Value, receiver: Value) -> Value {
    unsafe {
        if crate::proxy::is_proxy(x) {
            return crate::proxy::get(js, x, key, receiver);
        }
        if !x.is_object() || convert::array_index(key).is_some() {
            return get_elem_slow(js, x, key);
        }
        match convert::existing_key(js, key) {
            Ok(Some(atom)) => get_named(js, x.ptr(), atom, receiver),
            Ok(None) => absent(x),
            Err(_) => Value::EXCEPTION,
        }
    }
}

/// `x[name] = v` (borrowed), any receiver: `UNDEFINED`, or `EXCEPTION`.
pub(crate) unsafe fn set_atom(js: Js, x: Value, atom: u32, v: Value) -> Value {
    unsafe {
        if let Some(n) = atom_index(atom) {
            return set_elem_slow(js, x, Value::integer(n as i64), v);
        }
        set_other(js, x, atom, v)
    }
}

/// HasProperty(x, i): an array's or a string's own index below its length, else (a hole too) the
/// property named by the index on the object or its prototypes (a primitive's are its wrapper's:
/// String.prototype, Number.prototype, ...). Undefined and null have none.
pub(crate) unsafe fn has_index(x: Value, i: u64) -> bool {
    unsafe {
        // A proxy's indices are its target's: the `has` trap is `in`'s (`proxy.rs`).
        let x = crate::proxy::target_of(x);
        let own = if x.is_string() {
            convert::length(x) as u64
        } else if x.is_object() && (*x.ptr::<Header>()).kind == KIND_ARRAY {
            (*x.ptr::<Array>()).len as u64
        } else if let Some((_, len)) = crate::typedarray::info(x) {
            len as u64
        } else {
            0
        };
        // An array's hole is no element: its prototypes may have the index.
        if i < own && !(x.is_object() && (*x.ptr::<Header>()).kind == KIND_ARRAY && !crate::object::array_has(x.ptr::<Array>(), i as u32)) {
            return true;
        }
        let holder = if x.is_object() {
            x.ptr::<Obj>()
        } else if x.is_string() {
            realm::string_prototype()
        } else if x == Value::UNDEFINED || x == Value::NULL || x.is_cell() {
            return false;
        } else {
            realm::number_or_boolean_prototype(x)
        };
        if holder.is_null() {
            return false;
        }
        match u32::try_from(i) {
            Ok(n) if n != u32::MAX => super::elems::index_has(holder, n),
            // Past the indices: a property named by the number, looked up, not interned.
            _ => rt::find_wtf8(i.to_string().as_bytes()).is_some_and(|atom| lookup(holder, atom).is_some()),
        }
    }
}
