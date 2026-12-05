//! `Cx`: iteration from native code, and the objects a builtin's iterator is made of. The
//! protocol is the interpreter's (`interp/iter.rs`): a builtin that consumes an iterable
//! (`Array.from`, `Object.fromEntries`) drives it through `iterate`, which takes the VM's own walk
//! over an array or a string whose `[Symbol.iterator]` is the realm's, as `for..of` does.

use super::{Cx, Handle, Intrinsic, Key, KeyRef, Throw};
use crate::interp;
use crate::object::{Header, KIND_OBJECT, OBJECT_HEAD, Obj, Object, decref_if_heap, incref_if_heap, inline_slots, is_function_kind};
use crate::realm;
use crate::value::Value;

/// The two values an iterator is (`interp::iter`: the iterated value and its position, or the
/// iterator object and its `next`), owned, released when it goes.
struct Regs([Value; 2]);

impl Drop for Regs {
    fn drop(&mut self) {
        for v in self.0 {
            unsafe { decref_if_heap(v) };
        }
    }
}

impl Cx {
    /// Runs `f` on each value `iterable` gives, as `for (const v of iterable)` would, with
    /// `method` its `[Symbol.iterator]` as the builtin read it (GetIteratorFromMethod; a TypeError
    /// when it is not callable, or makes no object). `f` returns `Ok(true)` to go on, `Ok(false)`
    /// to stop: the iterator is closed (its `return` called, as by a `break`, which may raise).
    /// An `Err` from `f` closes it too, and is what comes out (whatever `return` raises then is
    /// dropped, as JS's IteratorClose with a throw completion has it). A step that raises (`next`
    /// threw, or gave no object) ends the iteration without closing. An array or a string whose
    /// method is the realm's is walked by the VM: no iterator object, no call.
    pub fn iterate(
        &mut self,
        iterable: &Handle,
        method: Handle,
        mut f: impl FnMut(&mut Cx, Handle) -> Result<bool, Throw>,
    ) -> Result<(), Throw> {
        let js = self.js();
        let mut it = Regs([iterable.clone().into_raw(), Value::UNDEFINED]);
        let p = it.0.as_mut_ptr();
        // The registers are this frame's: what the steps call runs above the native's arguments
        // (`js`) and never moves them.
        unsafe {
            if interp::iter_init_with(js, p, method.into_raw()) == Value::EXCEPTION {
                return Err(Throw::pending());
            }
            loop {
                let v = match interp::iter_step(js, p) {
                    Ok(Some(v)) => Handle::from_raw(v),
                    Ok(None) => return Ok(()),
                    Err(()) => return Err(Throw::pending()),
                };
                match f(self, v) {
                    Ok(true) => {}
                    Ok(false) => {
                        return if interp::iter_close(js, p, false) == Value::EXCEPTION { Err(Throw::pending()) } else { Ok(()) };
                    }
                    Err(t) => {
                        // The exception is taken out while `return` runs, which would replace it.
                        let e = self.catch(t);
                        let _ = interp::iter_close(js, p, true);
                        return Err(self.throw(e));
                    }
                }
            }
        }
    }

    /// IteratorStepValue on an iterator a builtin holds as a record (GetIteratorDirect: the
    /// iterator and the `next` it read from it once, an iterator helper's underlying one): `next`
    /// called on `iterator`, a TypeError when that gives no object, then its `done` and, unless
    /// done (`None`), its `value`, as a `for..of` step is. An `Err` leaves nothing to close, as in
    /// JS. `iterate` is the loop over an iterable; this is one step of an iterator.
    pub fn step_iterator(&mut self, iterator: &Handle, next: &Handle) -> Result<Option<Handle>, Throw> {
        let js = self.js();
        // An int32 in the second register is the VM's walk position (`interp::iter`): a `next`
        // that is one (which the step finds is no function) goes as the same number in a double.
        let next = if next.raw().is_int() { Value::number(next.raw().as_int() as f64) } else { next.clone().into_raw() };
        let mut it = Regs([iterator.clone().into_raw(), next]);
        // The registers are this frame's, as in `iterate`.
        match unsafe { interp::iter_step(js, it.0.as_mut_ptr()) } {
            Ok(v) => Ok(v.map(Handle::from_raw)),
            Err(()) => Err(Throw::pending()),
        }
    }

    /// IteratorClose(iterator, a normal completion), for an iterator a builtin steps itself
    /// (`step_iterator`): its `return` called when it has one; what that throws, or a result that
    /// is no object, is raised.
    pub fn close_iterator(&mut self, iterator: &Handle) -> Result<(), Throw> {
        let js = self.js();
        let mut it = Regs([iterator.clone().into_raw(), Value::UNDEFINED]);
        if unsafe { interp::iter_close(js, it.0.as_mut_ptr(), false) } == Value::EXCEPTION {
            return Err(Throw::pending());
        }
        Ok(())
    }

    /// IteratorClose(iterator, a throw completion): `t`'s exception is taken out while `return`
    /// runs, whatever that does is dropped, and the exception is raised again (IfAbruptCloseIterator
    /// is `Err(cx.close_iterator_on_throw(&it, t))`).
    pub fn close_iterator_on_throw(&mut self, iterator: &Handle, t: Throw) -> Throw {
        let e = self.catch(t);
        let js = self.js();
        let mut it = Regs([iterator.clone().into_raw(), Value::UNDEFINED]);
        let _ = unsafe { interp::iter_close(js, it.0.as_mut_ptr(), true) };
        self.throw(e)
    }

    /// CreateIterResultObject(value, done): `{ value, done }`, what an iterator's `next` returns.
    /// Its shape is made once with the realm (`realm::iter_result_shape`): a step of an iterator
    /// makes the object and nothing else.
    #[inline]
    pub fn iter_result(&mut self, value: Handle, done: bool) -> Handle {
        unsafe {
            let o = crate::rt::alloc(OBJECT_HEAD + 16) as *mut Object;
            let hdr = Header { rc: 1, kind: KIND_OBJECT, a: 0, b: 0, c: 0 };
            o.write(Object { obj: Obj { hdr, shape: realm::iter_result_shape() }, extra: core::ptr::null_mut() });
            *inline_slots(o) = value.into_raw();
            *inline_slots(o).add(1) = Value::bool(done);
            Handle::from_raw(Value::object(o as *const Header))
        }
    }

    /// A new plain object with no properties and no prototype (OrdinaryObjectCreate(null): what
    /// `Object.groupBy` returns), so that no key it is given meets an inherited property.
    pub fn object_without_prototype(&mut self) -> Handle {
        Handle::from_raw(crate::vm::new_object_proto(core::ptr::null_mut(), &[]))
    }

    /// A new plain object, no properties, whose prototype is the realm's `intrinsic` (an
    /// iterator's: `Intrinsic::ArrayIteratorPrototype`). The realm's prototypes outlive every
    /// object, so the object holds no count on it. Panics when the realm has no such prototype (a
    /// builtin's bug: its realm leaves out what it uses).
    pub fn new_object_from(&mut self, intrinsic: Intrinsic) -> Handle {
        let proto = realm::intrinsic_prototype(intrinsic).unwrap_or_else(|| panic!("the realm has no {intrinsic:?}"));
        Handle::from_raw(realm::new_instance(proto))
    }

    /// The value of `o`'s own data property `name` (with its count), without running anything:
    /// `None` when `o` has none of that name (an accessor is none either), as for a primitive.
    /// What a builtin reads its internal state with (`Name::internal`), where an inherited
    /// property must not count. Of an array, a typed array or a proxy, only what `define_hidden`
    /// put there under an internal name is found (a program's names are elements or a trap's).
    pub fn own_data(&mut self, o: &Handle, name: impl Key) -> Option<Handle> {
        let v = o.raw();
        if !v.is_object() {
            return None;
        }
        unsafe {
            let kind = (*v.ptr::<Header>()).kind;
            let atom = match name.key() {
                KeyRef::Text(t) => crate::rt::find_wtf8(t.as_bytes())?,
                KeyRef::Atom(atom) => atom,
            };
            if kind != KIND_OBJECT && !is_function_kind(kind) && !crate::rt::is_internal_key(atom) {
                return None;
            }
            let obj = v.ptr::<crate::object::Obj>();
            let shape = (*obj).shape;
            let slot = (*shape).find(atom)?;
            if (*shape).is_accessor(slot) {
                return None;
            }
            let x = *crate::property::slot_ptr(obj, slot);
            incref_if_heap(x);
            Some(Handle::from_raw(x))
        }
    }
}
