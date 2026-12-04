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

    /// Copies `n` bytes of the typed array `src`'s elements from its byte `from` to the typed
    /// array `dst`'s from its byte `to`, one by one upwards (what CopyDataBlockBytes does when the
    /// two are views of the same bytes), where they are: no buffer is made for either. `false`,
    /// with nothing copied, when either is no typed array or the bytes are not within its view.
    pub fn copy_typed_bytes(&mut self, src: &Handle, from: usize, dst: &Handle, to: usize, n: usize) -> bool {
        unsafe {
            let (Some((se, sp, sn)), Some((de, dp, dn))) = (crate::typedarray::data(src.raw()), crate::typedarray::data(dst.raw())) else { return false };
            if from.checked_add(n).is_none_or(|end| end > sn * se.size()) || to.checked_add(n).is_none_or(|end| end > dn * de.size()) {
                return false;
            }
            let (s, d) = (sp.add(from), dp.add(to));
            if s.add(n) <= d || d.add(n) <= s {
                core::ptr::copy_nonoverlapping(s, d, n);
            } else {
                for k in 0..n {
                    *d.add(k) = *s.add(k);
                }
            }
            true
        }
    }
}
