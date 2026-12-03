//! Weak references: a reference to an object that does not keep it alive.
//!
//! With reference counting an object is freed the moment its last count goes, so a weak
//! reference must be told at that moment. A `Weak` owns a slot that holds the object's address;
//! the runtime keeps, by address, the slots that point to each object that has any
//! (`REGISTRY`). When a cell is freed (`object::free_one`), its slots are emptied: after that
//! `Weak::get` answers `None`, and the address can be another object's.
//!
//! The free path must not pay for this: it tests one byte of a filter indexed by a few bits of
//! the cell's address (`watched`), and looks in the registry only where the byte says some
//! watched object shares those bits. The byte is a count of the registrations in its bucket
//! that stops at 255 and then stays (a bucket that full keeps being looked up, which costs time
//! and nothing else).
//!
//! Unlike JS's WeakRef, nothing keeps the target alive until the end of the current job: it is
//! gone as soon as the last strong reference is. A strong reference includes a register that
//! last held the object and has not been written since (a frame's dead temporaries are released
//! when it returns), so "the moment" can be the end of the function that dropped it.

use crate::object::{Header, incref};
use crate::value::Value;
use std::collections::HashMap;

const BUCKETS: usize = 4096;

/// How many registered slots point to an address of each bucket (saturating).
static mut FILTER: [u8; BUCKETS] = [0; BUCKETS];

/// The slots that point to each watched object, by its address.
static mut REGISTRY: Option<HashMap<usize, Vec<*mut *const Header>>> = None;

#[inline(always)]
fn bucket(h: *const Header) -> usize {
    // Cells are at least 16 bytes apart.
    (h as usize >> 4) & (BUCKETS - 1)
}

/// Whether the cell at `h` may have weak references (the test of the free path).
#[inline(always)]
pub(crate) unsafe fn watched(h: *const Header) -> bool {
    unsafe { *(&raw const FILTER as *const u8).add(bucket(h)) != 0 }
}

/// The cell at `h` is being freed: every weak reference to it is emptied.
#[cold]
#[inline(never)]
pub(crate) unsafe fn on_free(h: *const Header) {
    unsafe {
        let Some(reg) = (*(&raw mut REGISTRY)).as_mut() else { return };
        let Some(slots) = reg.remove(&(h as usize)) else { return };
        let f = (&raw mut FILTER as *mut u8).add(bucket(h));
        for slot in slots {
            *slot = core::ptr::null();
            if *f != u8::MAX {
                *f -= 1;
            }
        }
    }
}

/// A weak reference to an object: it answers with the object while something else keeps it
/// alive, and with nothing after.
pub struct Weak {
    /// The object's address, null once it is freed. Boxed: the registry points to it.
    slot: Box<*const Header>,
}

impl Weak {
    /// A weak reference to `target` (borrowed), which is an object.
    pub(crate) unsafe fn new(target: Value) -> Weak {
        unsafe {
            let h = target.ptr::<Header>() as *const Header;
            let mut slot = Box::new(h);
            let reg = (*(&raw mut REGISTRY)).get_or_insert_with(HashMap::new);
            reg.entry(h as usize).or_default().push(&raw mut *slot);
            let f = (&raw mut FILTER as *mut u8).add(bucket(h));
            *f = (*f).saturating_add(1);
            Weak { slot }
        }
    }

    /// The object, while it is alive.
    pub fn get(&self) -> Option<crate::native::Handle> {
        self.target().map(crate::native::Handle::from_raw)
    }

    /// The object (owned), while it is alive.
    pub(crate) fn target(&self) -> Option<Value> {
        let h = *self.slot;
        if h.is_null() {
            return None;
        }
        let v = Value::object(h);
        unsafe { incref(v) };
        Some(v)
    }
}

impl crate::native::Trace for Weak {}

impl Drop for Weak {
    fn drop(&mut self) {
        let h = *self.slot;
        if h.is_null() {
            return;
        }
        unsafe {
            let Some(reg) = (*(&raw mut REGISTRY)).as_mut() else { return };
            let me: *mut *const Header = &raw mut *self.slot;
            if let Some(slots) = reg.get_mut(&(h as usize)) {
                slots.retain(|s| *s != me);
                if slots.is_empty() {
                    reg.remove(&(h as usize));
                }
            }
            let f = (&raw mut FILTER as *mut u8).add(bucket(h));
            if *f != u8::MAX {
                *f -= 1;
            }
        }
    }
}
