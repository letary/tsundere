//! Maps and sets read where a call of their builtins would be: `map.get(k)`, `map.has(k)`,
//! `set.has(v)`, and the steps of a `for..of` (spread, a pattern, `yield*`, a builtin's
//! iteration) over a map's or a set's iterator. The data and the steps themselves are
//! `native::collection`'s, which the builtins (`map.rs`, `set.rs`) use too: here is only when
//! the interpreter may take them.
//!
//! **Calls.** The realm marks the functions it made for `Map.prototype.get` and `has` and
//! `Set.prototype.has` (`Native`'s `hdr.c`, `realm::mark_quick`). A `CallH` site whose callee
//! is one of them (the function object itself: a program that replaced the method, or a
//! subclass that overrides it, calls something else), with a receiver whose native data is a
//! map's or a set's (`object::HOST_MAP`, `HOST_SET`: what the builtin borrows), reads the table:
//! no window lent to a native, no `Cx`, no test of the data's type. Any other receiver (another
//! object, a primitive, a `Call` site's undefined) makes the call, which raises the builtin's
//! TypeError. The answer is the builtin's: the lookup is the same `Table::get` / `has`, and
//! neither runs code of the program.
//!
//! **Steps.** `init` takes the iterator a value's `[Symbol.iterator]` gives as JS's GetIterator
//! does (its `next` read once) and keeps the `next` it read. When that is the realm's `next` of
//! %MapIteratorPrototype% or %SetIteratorPrototype% (marked as above) and the iterator is that
//! kind of iterator, the second register holds `WALK` instead, and each step is the iterator's
//! own step (`MapIterator::step`): what that `next` would have returned the value of, with no
//! call and no result object. The iterator object is the program's, as it would be: it keeps its
//! place in the table, so an iterator the program holds (`const it = m.values()`) goes on where
//! the loop left it; closing the loop (`break`, `return`, a throw) asks it for `return` as for
//! any iterator; a `next` the program puts on the prototype after the loop started is not called,
//! as JS reads `next` once.

use super::natives::call_native;
use super::set;
use crate::native::collection::{self, Step};
use crate::object::{
    HOST_MAP, HOST_MAP_ITERATOR, HOST_SET, HOST_SET_ITERATOR, Header, KIND_NATIVE, Native, QUICK_MAP_GET, QUICK_MAP_HAS, QUICK_MAP_NEXT, QUICK_SET_HAS,
    QUICK_SET_NEXT, new_array,
};
use crate::value::Value;
use crate::vm::Vm;

/// The second register of an iterator the VM steps itself (`step`): a pattern of the special tag
/// that no program value has, as `iter::GENERATOR`.
pub(super) const WALK: Value = unsafe { Value::from_bits(Value::EXCEPTION.bits() + 3) };

/// What a missing argument reads as (a promoted constant: a static).
const UNDEFINED: &Value = &Value::UNDEFINED;

/// The call of the marked native `n` (its `hdr.c` not 0) on the window whose `this` is at `this`,
/// with `nargs` arguments after it, as `call_native` makes it: as a read of the receiver's table
/// when the receiver is what the builtin reads (the result, owned), else the call (a step's mark,
/// `next`, is always the call).
#[inline(never)]
pub(super) unsafe fn call(vm: *mut Vm, n: *const Native, this: *mut Value, nargs: usize) -> Value {
    unsafe { call_inline(vm, n, this, nargs) }
}

/// `call`, inline: in compiled code's call of such a builtin (`jit::calls::call`), which reaches
/// it with no call of its own in between.
#[inline(always)]
pub(super) unsafe fn call_inline(vm: *mut Vm, n: *const Native, this: *mut Value, nargs: usize) -> Value {
    unsafe {
        let key = if nargs > 0 { this.add(1) as *const Value } else { UNDEFINED as *const Value };
        let r = match (*n).obj.hdr.c {
            QUICK_MAP_GET => collection::get(*this, key),
            QUICK_MAP_HAS => collection::has(*this, key, HOST_MAP),
            QUICK_SET_HAS => collection::has(*this, key, HOST_SET),
            _ => None,
        };
        match r {
            Some(r) => {
                // What `call_native` does in these builds, here after the read, which ran no code
                // of the program and made nothing (the result's count is this call's).
                #[cfg(feature = "profile")]
                crate::profile::count(&crate::profile::NATIVE);
                #[cfg(feature = "stats")]
                crate::gc::stress(vm);
                r
            }
            None => call_native(vm, (*n).f, this, nargs),
        }
    }
}

/// Whether the iterator `iter` (borrowed) whose `next` is `next` is stepped by the VM: `next` is
/// the realm's `next` of its kind of iterator (`QUICK_MAP_NEXT`, `QUICK_SET_NEXT`) and `iter` is
/// a map's or a set's iterator of that kind.
#[inline]
pub(super) unsafe fn walks(next: Value, iter: Value) -> bool {
    unsafe {
        if !next.is_object() || (*next.ptr::<Header>()).kind != KIND_NATIVE {
            return false;
        }
        match (*next.ptr::<Header>()).c {
            QUICK_MAP_NEXT => collection::is_tagged(iter, HOST_MAP_ITERATOR),
            QUICK_SET_NEXT => collection::is_tagged(iter, HOST_SET_ITERATOR),
            _ => false,
        }
    }
}

/// A step of the iterator at `it` whose state is `WALK`: the next value (owned), the pair as a new
/// array for an iterator of entries; `None` once done, with the iterator let go (undefined in its
/// register), as after a `next` that said done. Nothing here runs code of the program or raises.
#[inline]
pub(super) unsafe fn step(it: *mut Value) -> Option<Value> {
    unsafe {
        match step_split(it, false) {
            Split::One(v) => Some(v),
            Split::Two(..) => unreachable!("a pair is split only when asked"),
            Split::Done => None,
        }
    }
}

/// What `step_split` gives.
pub(super) enum Split {
    /// An entries walk's key and value (owned), with no array made of them.
    Two(Value, Value),
    /// The next value (owned): a key or a value, or the pair as a new array.
    One(Value),
    /// The walk is done; the iterator is let go, as `step` lets it go.
    Done,
}

/// `step` for `IterNextPair` (`iter::step_pair`): when `split`, an entries walk's key and value as
/// they are, where its `next` would make an array of them for `[a, b]` to take apart again.
#[inline(always)]
pub(super) unsafe fn step_split(it: *mut Value, split: bool) -> Split {
    unsafe {
        match collection::step_iterator(*it) {
            Step::One(v) => Split::One(v.into_raw()),
            Step::Pair(k, v) if split => Split::Two(k.into_raw(), v.into_raw()),
            Step::Pair(k, v) => {
                let pair = [k.into_raw(), v.into_raw()];
                Split::One(Value::object(new_array(pair.as_ptr(), 2) as *const Header))
            }
            Step::Done(held) => {
                // The collection first: the iterator, which the register holds, outlives it.
                drop(held);
                set(it, Value::UNDEFINED);
                Split::Done
            }
        }
    }
}
