//! Spread and rest: a call or `new` whose arguments are an array the compiler built (`CallSpread`,
//! `NewSpread`), the parts of that array or of an array literal (`ArrPush`, `ArrSpread`), the rest
//! parameter (`pack_rest`), and a function's `length`, which the parameter count in its header no
//! longer gives once there are rest parameters and defaults.
//!
//! A rest parameter's function has `REST` as its header's parameter count, above any argument
//! count a call instruction can hold, so every call of it takes `fill_missing`'s cold path, which
//! gathers the arguments from the last parameter on into an array (`pack_rest`): the hot path of
//! a call is unchanged. `CallSpread` sets up a closure's parameters completely itself
//! (`spread_params`: the arguments past the parameters are dropped, a rest array is cut from the
//! argument array) and enters the call with a count that needs no filling; a native gets every
//! argument in the window, which is cleared after the call: those slots can lie past the
//! caller's frame, where nothing else would release them. `NewSpread` does the same around
//! `construct` (`New`'s protocol: R[A+3] holds the new target, a JS constructor is entered as a
//! call and returns to the `NewEnd` after it): a JS constructor gets its parameters as
//! `CallSpread` gives a closure its own, once a derived class's implicit constructor without
//! fields has been replaced by its parent (`resolve_forward`); a native or bound one gets every
//! argument. `super(...args)` is a `NewSpread` of the parent class.

use super::calls::{ENTER, call, call_other, construct, resolve_forward};
use super::iter::{init, step};
use crate::js::Js;
use crate::object::decref_if_heap;
use super::natives::call_native;
use super::{Ctl, St, next, reg, set};
use crate::error::STACK_OVERFLOW;
use crate::object::{Array, Closure, Header, KIND_BOUND, KIND_CLOSURE, KIND_NATIVE, Native, array_push, decref, incref, incref_if_heap, new_array};
use crate::opcode::{a, b, c};
use crate::value::Value;
use crate::vm::Vm;

/// The header's parameter count of a function with a rest parameter (see the module comment).
pub(crate) const REST: u8 = u8::MAX;

/// The most elements an array can hold, JS's limit (`array_push` relies on it).
const MAX_ARRAY: u32 = u32::MAX - 1;

/// The rest parameter of a call with `nargs` arguments from `p` (the callee's R[1]): the missing
/// fixed parameters become undefined, the arguments from the last parameter on move into an array
/// there. Every slot it moves from is left undefined: past the callee's registers nothing would
/// release it.
#[cold]
#[inline(never)]
pub(super) unsafe fn pack_rest(cl: *const Closure, p: *mut Value, nargs: usize) {
    unsafe {
        let fixed = (*(*cl).proto).nparams as usize - 1;
        for j in nargs..fixed {
            set(p.add(j), Value::UNDEFINED);
        }
        let extra = nargs.saturating_sub(fixed);
        let arr = new_array(p.add(fixed), extra);
        for j in fixed..nargs {
            *p.add(j) = Value::UNDEFINED;
        }
        set(p.add(fixed), Value::object(arr as *const Header));
    }
}

/// `CallSpread A B`: calls R[A] with the elements of the array R[A+4] as its arguments; `this` is
/// R[A+3] when B is 1 (a method call), undefined otherwise. One word, like every call (the
/// unwinder finds a caller's call instruction one word before its return pc).
#[inline(always)]
pub(super) unsafe fn op_callspread(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let fp = reg(s, a(i));
        if b(i) == 0 {
            set(fp.add(3), Value::UNDEFINED);
        }
        let f = *fp;
        let kind = if f.is_object() { (*f.ptr::<Header>()).kind } else { 0 };
        if kind == KIND_CLOSURE {
            check!(s, spread_params(s.vm, fp, f.ptr()));
            // The parameters are complete: a count of the header's needs no filling.
            return call(s, fp, (*f.ptr::<Header>()).a as usize);
        }
        if kind == KIND_NATIVE || kind == KIND_BOUND {
            let n = check!(s, unpack(s.vm, fp)).as_int() as usize;
            let r = if kind == KIND_NATIVE { call_native(s.vm, (*f.ptr::<Native>()).f, fp.add(3), n) } else { call_other(s.vm, fp, n) };
            clear(fp.add(4), n);
            let r = check!(s, r);
            set(fp, r);
            return next(s);
        }
        // Not a function: `call` raises.
        set(fp.add(4), Value::UNDEFINED);
        call(s, fp, 0)
    }
}

/// `NewSpread A C`: `new R[A]` with the elements of the array R[A+4] as its arguments and the new
/// target in R[A+3]; R[C] keeps the object made for a JS constructor (`New`'s protocol).
#[inline(always)]
pub(super) unsafe fn op_newspread(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let fp = reg(s, a(i));
        resolve_forward(fp);
        let f = *fp;
        if f.is_object() && (*f.ptr::<Header>()).kind == KIND_CLOSURE {
            check!(s, spread_params(s.vm, fp, f.ptr()));
            // The parameters are complete: a count of the header's needs no filling.
            let n = (*f.ptr::<Header>()).a as usize;
            let r = check!(s, construct(s.vm, fp, n, reg(s, c(i))));
            if r == ENTER {
                return call(s, fp, n);
            }
            set(fp, r);
            return next(s);
        }
        let n = check!(s, unpack(s.vm, fp)).as_int() as usize;
        let r = construct(s.vm, fp, n, reg(s, c(i)));
        clear(fp.add(4), n);
        let r = check!(s, r);
        set(fp, r);
        next(s)
    }
}

/// Whether the stack has room for `n` slots from `p`.
unsafe fn room(vm: *mut Vm, p: *mut Value, n: usize) -> bool {
    unsafe { p as usize + n * size_of::<Value>() <= (*vm).stack_end as usize }
}

/// A closure's parameters from the argument array in R[A+4] of the window at `fp`: what `CallM`
/// and `fill_missing` would have left there. `UNDEFINED`, or `EXCEPTION` when the stack has no
/// room for the frame.
unsafe fn spread_params(vm: *mut Vm, fp: *mut Value, cl: *const Closure) -> Value {
    unsafe {
        if !room(vm, fp.add(3), (*cl).obj.hdr.b as usize) {
            return (*vm).throw_range_error(STACK_OVERFLOW);
        }
        let args = *fp.add(4);
        let arr = args.ptr::<Array>();
        let n = (*arr).len as usize;
        let rest = (*cl).obj.hdr.a == REST;
        let fixed = if rest { (*(*cl).proto).nparams as usize - 1 } else { (*cl).obj.hdr.a as usize };
        let p = fp.add(4);
        // The first write replaces the array in R[A+4]: it is held until the end.
        incref(args);
        for j in 0..fixed {
            let v = crate::object::array_get(arr, j as u32);
            incref_if_heap(v);
            set(p.add(j), v);
        }
        if rest {
            let extra = n.saturating_sub(fixed);
            // The rest of the arguments, a hole among them as undefined.
            let tail: Vec<Value> = (fixed..fixed + extra).map(|j| crate::object::array_get(arr, j as u32)).collect();
            for v in &tail {
                incref_if_heap(*v);
            }
            let r = new_array(tail.as_ptr(), extra);
            set(p.add(fixed), Value::object(r as *const Header));
        } else if fixed == 0 {
            set(p, Value::UNDEFINED);
        }
        decref(args);
        Value::UNDEFINED
    }
}

/// Moves the elements of the argument array in R[A+4] of the window at `fp` into the window's
/// argument slots: their count (an int32), or `EXCEPTION` when the stack has no room.
unsafe fn unpack(vm: *mut Vm, fp: *mut Value) -> Value {
    unsafe {
        let args = *fp.add(4);
        let arr = args.ptr::<Array>();
        let n = (*arr).len as usize;
        if !room(vm, fp.add(4), n) {
            return (*vm).throw_range_error(STACK_OVERFLOW);
        }
        incref(args);
        for j in 0..n {
            let v = crate::object::array_get(arr, j as u32);
            incref_if_heap(v);
            set(fp.add(4 + j), v);
        }
        if n == 0 {
            set(fp.add(4), Value::UNDEFINED);
        }
        decref(args);
        Value::int(n as i32)
    }
}

/// Releases `n` argument slots from `p` after a call.
unsafe fn clear(p: *mut Value, n: usize) {
    unsafe {
        for j in 0..n {
            set(p.add(j), Value::UNDEFINED);
        }
    }
}

/// Appends an owned value to an array the compiler made, or raises JS's RangeError past the
/// length limit (`UNDEFINED` / `EXCEPTION`).
unsafe fn push_owned(vm: *mut Vm, arr: *mut Array, v: Value) -> Value {
    unsafe {
        if (*arr).len >= MAX_ARRAY {
            if v.is_heap() {
                decref(v);
            }
            return (*vm).throw_range_error("Invalid array length");
        }
        match array_push(arr, v) {
            Ok(()) => Value::UNDEFINED,
            Err(e) => e.throw(vm),
        }
    }
}

/// `ArrPush A B`: appends R[B] to the array R[A] (an array literal or argument list after a
/// spread).
#[inline(always)]
pub(super) unsafe fn op_arrpush(s: &mut St, i: u32) -> Ctl {
    unsafe {
        let v = *reg(s, b(i));
        incref_if_heap(v);
        check!(s, push_owned(s.vm, (*reg(s, a(i))).ptr(), v));
        next(s)
    }
}

/// `ArrSpread A B`: appends every value of the iterable R[B] to the array R[A] (`...x`).
#[inline(always)]
pub(super) unsafe fn op_arrspread(s: &mut St, i: u32) -> Ctl {
    unsafe {
        check!(s, spread_into(s.vm, Js::frame(s.vm, s.base).top, (*reg(s, a(i))).ptr(), *reg(s, b(i))));
        next(s)
    }
}

#[inline(never)]
unsafe fn spread_into(vm: *mut Vm, top: *mut Value, arr: *mut Array, x: Value) -> Value {
    unsafe {
        // A typed array whose iteration runs no code: its elements, read where they are.
        if let Some(t) = crate::typedarray::as_typed(x)
            && crate::realm::plain_iteration(x)
            && (*arr).len as u64 + (*t).len as u64 <= MAX_ARRAY as u64
        {
            let n = (*t).len as usize;
            if let Err(e) = crate::object::array_reserve(arr, (*arr).len as usize + n) {
                return e.throw(vm);
            }
            for k in 0..n {
                // The room was reserved, up to the length limit.
                if let Err(e) = array_push(arr, crate::typedarray::load_value(t, k)) {
                    return e.throw(vm);
                }
            }
            return Value::UNDEFINED;
        }
        // An iterator of its own, outside the registers (what it calls runs above the frame,
        // `top`); it holds a count on each of its two values until it is done.
        let js = Js { vm, top };
        incref_if_heap(x);
        let mut it = [x, Value::UNDEFINED];
        let drop_it = |it: &[Value; 2]| {
            decref_if_heap(it[0]);
            decref_if_heap(it[1]);
        };
        if init(js, it.as_mut_ptr()) == Value::EXCEPTION {
            drop_it(&it);
            return Value::EXCEPTION;
        }
        loop {
            match step(js, it.as_mut_ptr()) {
                Ok(Some(v)) => {
                    if push_owned(vm, arr, v) == Value::EXCEPTION {
                        drop_it(&it);
                        return Value::EXCEPTION;
                    }
                }
                Ok(None) => break,
                Err(()) => {
                    drop_it(&it);
                    return Value::EXCEPTION;
                }
            }
        }
        drop_it(&it);
        Value::UNDEFINED
    }
}
