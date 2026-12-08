//! Exceptions in the interpreter: raising the pending exception at the current instruction
//! (`throw`), the unwinder, and `Throw`.
//!
//! An exception is a value pending in the VM (`Vm::exception`) while this code looks for a
//! handler. A function's handlers are its `Proto::handlers`: instruction ranges, innermost first,
//! each with the register that receives the value and the instruction to continue at. Entering a
//! `try` costs nothing; all the work is here, on the cold path.
//!
//! The instruction that raised it is `pc` in the frame where it happened and the call in every
//! frame the search passes: a caller's return pc minus one word (a call is one word), or the
//! property instruction that entered a getter or a setter. A frame
//! with no handler for it returns as `op_ret` does, without a result. The registers of a frame
//! that catches are left as they are: by the frame rules every one holds a valid value, and the
//! temporaries above the handler's registers are released when they are overwritten or the frame
//! returns. Compiled code never unwinds: an instruction it runs that raises makes it leave with
//! that instruction's index and the exception pending (`JitEntry`), and the search starts there,
//! so every frame the search sees is an interpreter frame. A frame compiled code called returns
//! to `JIT_RET`, where the search stops (the call reports the exception to compiled code).

use super::{Ctl, St, reg, set};
use crate::object::{Closure, decref, incref_if_heap};
use crate::opcode::a;
use crate::value::Value;

/// Unwinds from the instruction at `s.pc`; the body returns this, as it would `next(s)`.
#[inline(always)]
pub(super) unsafe fn throw(s: &mut St) -> Ctl {
    *s = unsafe { unwind(*s) };
    Ctl::Next
}

/// The state at the handler that takes the pending exception: its frame, with the value in the
/// handler's register and `pc` at its target. At the host's pseudo-frame (the closure with no
/// `Proto`) the search stops at the `Halt` that returns `EXCEPTION` to `Vm::call`.
#[cold]
#[inline(never)]
pub(super) unsafe fn unwind(mut s: St) -> St {
    unsafe {
        // An instruction compiled code runs through its handler (`interp/jit`, "Steps")
        // raised: nothing unwinds here. The step reports it, compiled code leaves with the
        // instruction's index, and the unwinding starts there, from the interpreter.
        if s.base == (*s.vm).jit_step_base {
            (*s.vm).jit_step_base = core::ptr::null_mut();
            return s;
        }
        // A new target `New` handed to a constructor that failed before its first instruction.
        let nt = core::mem::replace(&mut (*s.vm).new_target, Value::UNDEFINED);
        if nt.is_heap() {
            decref(nt);
        }
        let mut at = s.pc;
        loop {
            let cl = (*s.base.sub(3)).ptr::<Closure>();
            let p = (*cl).proto;
            if p.is_null() {
                s.pc = (*s.vm).host_code.as_ptr().add(2);
                return s;
            }
            let ix = at.offset_from((*cl).code) as u32;
            // `TSUN_TRACE_THROW=1`: each frame an exception passes, innermost first (until there
            // are line tables, the way to find where a program failed: `tsun-dev dis` shows the
            // instruction).
            if trace_throws() {
                eprintln!("  at {} +{ix}", (*p).name);
            }
            if (*s.vm).tracing {
                (*s.vm).trace_frame(&*p, ix);
            }
            if let Some(h) = (*p).handlers.iter().find(|h| h.start <= ix && ix < h.end) {
                let v = (*s.vm).take_exception();
                set(s.base.add(h.reg as usize), v);
                s.pc = (*cl).code.add(h.target as usize);
                return s;
            }
            // No handler: the frame goes. Its window is released; the callee slot, where a result
            // would land, is left undefined; the callee is released last (a register may hold
            // the same closure).
            let base = s.base;
            let nregs = (*cl).obj.hdr.b as usize;
            for j in 0..nregs {
                let p = base.add(j);
                let x = *p;
                if x.is_heap() {
                    *p = Value::UNDEFINED;
                    decref(x);
                }
            }
            let ret = (*base.sub(2)).0 as *const u32;
            let cb = (*base.sub(1)).0 as *mut Value;
            let fp = base.sub(3);
            let callee = *fp;
            *fp = Value::UNDEFINED;
            decref(callee);
            s.base = cb;
            s.k = (*(*cb.sub(3)).ptr::<Closure>()).k;
            #[cfg(feature = "profile")]
            crate::profile::on_resume(cb);
            s.pc = ret;
            // The frame was called by compiled code (`interp/jit`, "Calls"): the nested run
            // ends with the exception, which compiled code then raises at its call, as the
            // interpreter would have.
            if core::ptr::eq(ret, &raw const super::base::JIT_RET[0]) {
                s.pc = (*s.vm).host_code.as_ptr().add(2);
                return s;
            }
            // The instruction of the caller that this frame was entered from: the call before
            // the return address, or the property instruction a getter or a setter left below
            // its frame (`accessors.rs`).
            at = if super::accessors::is_accessor_ret(ret) { (*fp.sub(1)).0 as *const u32 } else { ret.sub(1) };
        }
    }
}

/// Whether `TSUN_TRACE_THROW` is set (read once).
fn trace_throws() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("TSUN_TRACE_THROW").is_some())
}

/// `Throw A`: throws R[A].
#[inline(always)]
pub(super) unsafe fn op_throw(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let v = *reg(s, a(i));
        incref_if_heap(v);
        (*s.vm).throw(v);
        throw(s)
    }
}
