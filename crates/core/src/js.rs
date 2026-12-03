//! Running JS from inside an operation: a getter or a setter a property access finds, the
//! `toString` / `valueOf` a conversion calls (ToPrimitive), a constructor `new` runs nested.
//!
//! An operation that may do so carries a `Js`: the VM and the first slot of its register stack at
//! or above which nothing is live, where the nested run builds its pseudo-frame (`Vm::call_at`).
//! An opcode's slow path finds it from its frame (`Js::frame`: the frame's registers end at
//! `base + nregs`, and by the frame rules everything above them is dead), a native function from
//! the VM's record of its call (`Js::native`). The fast paths never build one: a slow path takes
//! the frame's `base`, one more register argument, and makes its `Js` only when it needs it.
//!
//! A nested run may call natives, which write the VM's native record; `call` puts it back, so the
//! operation that called out (a native's conversion, say) still sees its own.

use crate::object::Closure;
use crate::value::Value;
use crate::vm::Vm;

/// Where an operation may run JS (see the module comment).
#[derive(Clone, Copy)]
pub(crate) struct Js {
    pub vm: *mut Vm,
    pub top: *mut Value,
}

impl Js {
    /// In the slow path of an opcode of the frame at `base`.
    ///
    /// # Safety
    ///
    /// `base` is the running frame's: its callee slot holds its closure.
    #[inline(always)]
    pub(crate) unsafe fn frame(vm: *mut Vm, base: *mut Value) -> Js {
        unsafe {
            let cl = (*base.sub(3)).ptr::<Closure>();
            Js { vm, top: base.add((*cl).obj.hdr.b as usize) }
        }
    }

    /// In a native function's call (`Cx`): above its arguments.
    #[inline(always)]
    pub(crate) unsafe fn native(vm: *mut Vm) -> Js {
        unsafe { Js { vm, top: (*vm).native.top } }
    }

    /// `f.call(this, ...args)`, all borrowed: the result (owned) or `EXCEPTION`.
    ///
    /// # Safety
    ///
    /// The values are live; `top` is free (see the module comment).
    pub(crate) unsafe fn call(self, f: Value, this: Value, args: &[Value]) -> Value {
        unsafe {
            let native = (*self.vm).native;
            (*self.vm).native.new_target = Value::UNDEFINED;
            let r = (*self.vm).call_at(self.top, f, this, args);
            (*self.vm).native = native;
            r
        }
    }

    /// Raises a TypeError with this message; `EXCEPTION`.
    pub(crate) fn type_error(self, msg: &str) -> Value {
        unsafe { (*self.vm).throw_type_error(msg) }
    }
}
