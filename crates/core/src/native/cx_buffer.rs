//! `Cx`: the bytes of an ArrayBuffer, for what reads or writes them other than as a typed array's
//! elements (`DataView`, `ArrayBuffer.prototype.slice`). The buffers are `typedarray.rs`'s.

use super::{Class, Cx, Handle};
use crate::value::Value;

impl Cx {
    /// A new ArrayBuffer, an instance of `class` itself, holding a copy of `bytes` (at most
    /// `MAX_BYTES` of them).
    pub fn array_buffer_from(&mut self, class: &'static Class, bytes: &[u8]) -> Handle {
        let own = self.class_prototype(class);
        let data = Box::new(crate::typedarray::buffer_from(bytes));
        Handle::from_raw(unsafe { crate::func::host_instance(own.raw(), Value::UNDEFINED, data) })
    }

    /// Runs `f` on the bytes of `buffer`, when it is an ArrayBuffer. `f` cannot reach the VM (it
    /// gets no `Cx`), so no view of the buffer reads or writes them while it runs, and no JS
    /// does.
    pub fn with_buffer<R>(&mut self, buffer: &Handle, f: impl FnOnce(&mut [u8]) -> R) -> Option<R> {
        unsafe { crate::typedarray::with_bytes(buffer.raw(), f) }
    }
}
