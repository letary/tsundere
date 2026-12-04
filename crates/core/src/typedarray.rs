//! Typed arrays and the buffers they view.
//!
//! An `ArrayBuffer` is a host object (`object::alloc_host`) whose data is a `Buffer`: a block of
//! bytes of a fixed length, zeroed, or the host's memory (`buffer_external`). A typed array is a
//! cell of its own kind (`Typed`) that holds a count on its buffer and a pointer into its bytes:
//! the element paths (`get_elem`, `set_elem`, asked by the generic element paths before anything
//! else) read and write there with no conversion but the element's own. A buffer never moves or
//! shrinks while it lives, so the pointer stays good for as long as the count is held.
//!
//! A typed array's `length`, `byteLength`, `byteOffset` and `buffer` are answered here
//! (`named`), its methods are its prototype's (one prototype per element type; its shape grows
//! from the empty one of that prototype, with no inline slots: named properties are in its
//! overflow array, at the offset every kind has it). A read past the end is
//! undefined and a write past the end does nothing, as in JS. Elements are in the machine's
//! byte order.

use crate::js::Js;
use crate::object::{Header, Obj, decref, host_data, incref};
use crate::rt::{self, ATOM_LENGTH};
use crate::string::convert;
use crate::value::Value;

pub(crate) const KIND_TYPED: u8 = 10;

/// The element type of a typed array (`Typed`'s `hdr.a`).
#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Elem {
    Int8,
    Uint8,
    Uint8Clamped,
    Int16,
    Uint16,
    Int32,
    Uint32,
    Float32,
    Float64,
}

impl Elem {
    /// The bytes of one element.
    pub const fn size(self) -> usize {
        match self {
            Elem::Int8 | Elem::Uint8 | Elem::Uint8Clamped => 1,
            Elem::Int16 | Elem::Uint16 => 2,
            Elem::Int32 | Elem::Uint32 | Elem::Float32 => 4,
            Elem::Float64 => 8,
        }
    }

    /// The name of the typed arrays of this type (`Float32Array`).
    pub const fn name(self) -> &'static str {
        match self {
            Elem::Int8 => "Int8Array",
            Elem::Uint8 => "Uint8Array",
            Elem::Uint8Clamped => "Uint8ClampedArray",
            Elem::Int16 => "Int16Array",
            Elem::Uint16 => "Uint16Array",
            Elem::Int32 => "Int32Array",
            Elem::Uint32 => "Uint32Array",
            Elem::Float32 => "Float32Array",
            Elem::Float64 => "Float64Array",
        }
    }

    fn of(byte: u8) -> Elem {
        debug_assert!(byte <= Elem::Float64 as u8);
        // SAFETY: `hdr.a` of a `Typed` was written from an `Elem`.
        unsafe { core::mem::transmute(byte) }
    }
}

/// An ArrayBuffer's data: `len` bytes at `data`, a box of the buffer's own, or the host's memory
/// with what gives it back (`release`, called with its pointer when the buffer is freed).
pub(crate) struct Buffer {
    data: *mut u8,
    len: usize,
    release: Option<(crate::host::Finalizer, *mut core::ffi::c_void)>,
}

impl Buffer {
    fn own(bytes: Box<[u8]>) -> Buffer {
        let len = bytes.len();
        Buffer { data: Box::into_raw(bytes) as *mut u8, len, release: None }
    }

    fn bytes(&mut self) -> &mut [u8] {
        // SAFETY: `data` is good for `len` bytes while the buffer lives (`own`, or the host's
        // promise in `buffer_external`); `&mut self` is the one way to them from here.
        unsafe { core::slice::from_raw_parts_mut(self.data, self.len) }
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        match self.release {
            // SAFETY: the bytes are the box `own` took apart.
            None => drop(unsafe { Box::from_raw(core::ptr::slice_from_raw_parts_mut(self.data, self.len)) }),
            Some((release, opaque)) => unsafe { release(opaque) },
        }
    }
}

/// A typed array: `len` elements of the type in `hdr.a`, at `data`.
#[repr(C)]
pub(crate) struct Typed {
    pub obj: Obj,
    /// Null: it has no properties of its own (the field is where every object's is).
    pub extra: *mut Value,
    data: *mut u8,
    pub len: u32,
    /// Where `data` starts in the buffer, in bytes.
    offset: u32,
    /// Owned: the ArrayBuffer object `data` points into.
    buffer: Value,
}

// Its named properties are where every kind's are (`object::Object::extra`).
const _: () = assert!(core::mem::offset_of!(Typed, extra) == 16);

/// Where compiled code finds a typed array's data and its length (`interp/jit.rs`).
#[cfg(feature = "jit")]
pub(crate) const DATA_OFFSET: usize = core::mem::offset_of!(Typed, data);
#[cfg(feature = "jit")]
pub(crate) const LEN_OFFSET: usize = core::mem::offset_of!(Typed, len);

impl crate::native::Trace for Buffer {}

impl Typed {
    /// Where the count on its buffer is, for the collector.
    pub(crate) unsafe fn buffer_place(t: *mut Typed) -> *mut Value {
        unsafe { &raw mut (*t).buffer }
    }
}

/// The longest buffer, in bytes: an element index fits an int32, and a typed array's length is
/// below `MAX_LENGTH` (the counter proof's bound).
pub const MAX_BYTES: usize = crate::MAX_LENGTH as usize - 1;

/// A new buffer's data: `len` zero bytes.
pub(crate) fn buffer(len: usize) -> Buffer {
    Buffer::own(vec![0u8; len].into_boxed_slice())
}

/// The length in bytes of the ArrayBuffer `v`, when it is one.
pub(crate) unsafe fn buffer_len(v: Value) -> Option<usize> {
    unsafe { host_data(v)?.downcast_ref::<Buffer>().map(|b| b.len) }
}

/// A new buffer's data: a copy of `bytes`.
pub(crate) fn buffer_from(bytes: &[u8]) -> Buffer {
    Buffer::own(bytes.into())
}

/// A new buffer's data: `len` bytes of the host's at `data`, not copied; `release` gets `opaque`
/// when the buffer is freed.
///
/// # Safety
///
/// `data` is valid for reads and writes of `len` bytes until `release` is called (any pointer
/// when `len` is 0).
pub(crate) unsafe fn buffer_external(data: *mut u8, len: usize, release: crate::host::Finalizer, opaque: *mut core::ffi::c_void) -> Buffer {
    let data = if len == 0 || data.is_null() { core::ptr::NonNull::<u8>::dangling().as_ptr() } else { data };
    Buffer { data, len, release: Some((release, opaque)) }
}

/// Where the bytes of the ArrayBuffer `v` are and how many, when it is one: no reference to them
/// is made here, so a host may hold views of its own while it asks.
pub(crate) unsafe fn buffer_bytes(v: Value) -> Option<(*mut u8, usize)> {
    unsafe { host_data(v)?.downcast_mut::<Buffer>().map(|b| (b.data, b.len)) }
}

/// The bytes of the buffer `v` is or views: an ArrayBuffer's own, a typed array's buffer's (all of
/// them, not only the view's), as `buffer_bytes`.
pub(crate) unsafe fn extent(v: Value) -> Option<(*mut u8, usize)> {
    unsafe {
        match as_typed(v) {
            Some(t) => buffer_bytes((*t).buffer),
            None => buffer_bytes(v),
        }
    }
}

/// The bytes of the ArrayBuffer `v`, when it is one, lent to `f`. The views of the buffer point
/// into the same bytes; `f` reaches no VM, so none of them is read or written while it runs.
pub(crate) unsafe fn with_bytes<R>(v: Value, f: impl FnOnce(&mut [u8]) -> R) -> Option<R> {
    unsafe { host_data(v)?.downcast_mut::<Buffer>().map(|b| f(b.bytes())) }
}

/// A typed array of `len` elements of `elem` over the ArrayBuffer `buffer` (borrowed) from byte
/// `offset`, whose prototype is `proto` (a realm prototype). `None` when `buffer` is no
/// ArrayBuffer, the offset is not a multiple of the element size or the view does not fit.
pub(crate) unsafe fn new(proto: *mut Obj, elem: Elem, buffer: Value, offset: usize, len: usize) -> Option<Value> {
    unsafe {
        let b = host_data(buffer)?.downcast_mut::<Buffer>()?;
        let end = len.checked_mul(elem.size())?.checked_add(offset)?;
        if offset % elem.size() != 0 || end > b.len {
            return None;
        }
        incref(buffer);
        let t = rt::alloc(size_of::<Typed>()) as *mut Typed;
        t.write(Typed {
            obj: Obj { hdr: Header { rc: 1, kind: KIND_TYPED, a: elem as u8, b: 0, c: 0 }, shape: rt::root_shape(proto, 0) },
            extra: core::ptr::null_mut(),
            data: b.data.add(offset),
            len: len as u32,
            offset: offset as u32,
            buffer,
        });
        Some(Value::object(t as *const Header))
    }
}

/// Frees a typed array's cell (`object::free_one`): its named properties, the count on its
/// prototype when its shape holds one (`Object.setPrototypeOf`), its buffer.
pub(crate) unsafe fn free(h: *mut Header) {
    unsafe {
        crate::object::release_function_props(h);
        decref((*(h as *mut Typed)).buffer);
        rt::free(h as *mut u8, size_of::<Typed>());
    }
}

/// The typed array `v` is, if it is one.
#[inline(always)]
pub(crate) unsafe fn as_typed(v: Value) -> Option<*mut Typed> {
    unsafe { (v.is_object() && (*v.ptr::<Header>()).kind == KIND_TYPED).then(|| v.ptr::<Typed>()) }
}

/// The element type of the typed array `v`, where its elements are and how many.
pub(crate) unsafe fn data(v: Value) -> Option<(Elem, *mut u8, usize)> {
    unsafe { as_typed(v).map(|t| (Elem::of((*t).obj.hdr.a), (*t).data, (*t).len as usize)) }
}

/// The element type and the length of the typed array `v`.
pub(crate) unsafe fn info(v: Value) -> Option<(Elem, usize)> {
    unsafe { as_typed(v).map(|t| (Elem::of((*t).obj.hdr.a), (*t).len as usize)) }
}

/// Element `i` (below the length) as a value: the generic element read's fast path.
#[inline(always)]
pub(crate) unsafe fn load_value(t: *const Typed, i: usize) -> Value {
    unsafe { load(t, i) }
}

/// Element `i` (below the length) as a value.
#[inline(always)]
unsafe fn load(t: *const Typed, i: usize) -> Value {
    unsafe {
        let p = (*t).data.add(i * Elem::of((*t).obj.hdr.a).size());
        match Elem::of((*t).obj.hdr.a) {
            Elem::Int8 => Value::int(*(p as *const i8) as i32),
            Elem::Uint8 | Elem::Uint8Clamped => Value::int(*p as i32),
            Elem::Int16 => Value::int((p as *const i16).read_unaligned() as i32),
            Elem::Uint16 => Value::int((p as *const u16).read_unaligned() as i32),
            Elem::Int32 => Value::int((p as *const i32).read_unaligned()),
            Elem::Uint32 => Value::integer((p as *const u32).read_unaligned() as i64),
            Elem::Float32 => Value::number((p as *const f32).read_unaligned() as f64),
            Elem::Float64 => Value::number((p as *const f64).read_unaligned()),
        }
    }
}

/// Element `i` (below the length) as a double: what the guarded read `GetTypedF` gives.
#[inline(always)]
pub(crate) unsafe fn load_f64(t: *const Typed, i: usize) -> f64 {
    unsafe {
        let p = (*t).data.add(i * Elem::of((*t).obj.hdr.a).size());
        match Elem::of((*t).obj.hdr.a) {
            Elem::Int8 => *(p as *const i8) as f64,
            Elem::Uint8 | Elem::Uint8Clamped => *p as f64,
            Elem::Int16 => (p as *const i16).read_unaligned() as f64,
            Elem::Uint16 => (p as *const u16).read_unaligned() as f64,
            Elem::Int32 => (p as *const i32).read_unaligned() as f64,
            Elem::Uint32 => (p as *const u32).read_unaligned() as f64,
            Elem::Float32 => (p as *const f32).read_unaligned() as f64,
            Elem::Float64 => (p as *const f64).read_unaligned(),
        }
    }
}

/// Element `i` (below the length) as an int32, for the element types whose values are int32s
/// (`None` for `Uint32` and the floats): what the guarded read `GetTypedW` gives.
#[inline(always)]
pub(crate) unsafe fn load_i32(t: *const Typed, i: usize) -> Option<i32> {
    unsafe {
        let p = (*t).data.add(i * Elem::of((*t).obj.hdr.a).size());
        Some(match Elem::of((*t).obj.hdr.a) {
            Elem::Int8 => *(p as *const i8) as i32,
            Elem::Uint8 | Elem::Uint8Clamped => *p as i32,
            Elem::Int16 => (p as *const i16).read_unaligned() as i32,
            Elem::Uint16 => (p as *const u16).read_unaligned() as i32,
            Elem::Int32 => (p as *const i32).read_unaligned(),
            Elem::Uint32 | Elem::Float32 | Elem::Float64 => return None,
        })
    }
}

/// Writes the double `f` to element `i` (below the length), as a write of the number does: the
/// guarded write `SetTypedF`.
#[inline(always)]
pub(crate) unsafe fn store_f64(t: *mut Typed, i: usize, f: f64) {
    unsafe { store(t, i, f) }
}

/// Writes the int32 `n` to element `i` (below the length), as a write of the number does: the
/// guarded write `SetTypedW`.
#[inline(always)]
pub(crate) unsafe fn store_i32(t: *mut Typed, i: usize, n: i32) {
    unsafe {
        let elem = Elem::of((*t).obj.hdr.a);
        let p = (*t).data.add(i * elem.size());
        match elem {
            Elem::Int8 | Elem::Uint8 => *p = n as u8,
            Elem::Int16 | Elem::Uint16 => (p as *mut u16).write_unaligned(n as u16),
            Elem::Int32 | Elem::Uint32 => (p as *mut u32).write_unaligned(n as u32),
            _ => store(t, i, n as f64),
        }
    }
}

/// Writes the number `f` to element `i` (below the length), converted as the element type
/// converts (modulo 2^n for the integers, clamped and rounded to even for `Uint8Clamped`).
#[inline(always)]
unsafe fn store(t: *mut Typed, i: usize, f: f64) {
    unsafe {
        let elem = Elem::of((*t).obj.hdr.a);
        let p = (*t).data.add(i * elem.size());
        let int = || crate::number::to_int32(f);
        match elem {
            Elem::Int8 | Elem::Uint8 => *p = int() as u8,
            Elem::Uint8Clamped => *p = if f.is_nan() { 0 } else { f.clamp(0.0, 255.0).round_ties_even() as u8 },
            Elem::Int16 | Elem::Uint16 => (p as *mut u16).write_unaligned(int() as u16),
            Elem::Int32 | Elem::Uint32 => (p as *mut u32).write_unaligned(int() as u32),
            Elem::Float32 => (p as *mut f32).write_unaligned(f as f32),
            Elem::Float64 => (p as *mut f64).write_unaligned(f),
        }
    }
}

/// What a property key is to a typed array (CanonicalNumericIndexString): `None` for a name (a
/// symbol, a string that is no number's text), `Some(Some(i))` for an array index (an element
/// when below the length), `Some(None)` for any other number or number's text (`-1`, `1.5`,
/// `"-0"`, `NaN`): no element, and never an ordinary property either: reading it gives
/// undefined, writing it does nothing, `in` says false.
pub(crate) unsafe fn numeric_key(key: Value) -> Option<Option<u32>> {
    unsafe {
        if let Some(i) = convert::array_index(key) {
            return Some(Some(i));
        }
        if key.is_int() || key.is_double() {
            return Some(None);
        }
        if !key.is_string() {
            return None;
        }
        numeric_units(crate::string::units(key.ptr()))
    }
}

/// `numeric_key` of a property name (an atom): the text of a name a program wrote (`t["-1"]`
/// compiles to a named access).
pub(crate) fn numeric_atom(atom: u32) -> Option<Option<u32>> {
    // A numeric text is ASCII, which is the same in WTF-8 and in units.
    if rt::is_symbol_key(atom) { None } else { numeric_units(crate::string::Units::Narrow(rt::atom_wtf8(atom))) }
}

/// `numeric_key` of a string's units.
fn numeric_units(u: crate::string::Units) -> Option<Option<u32>> {
    if let Some(i) = convert::index_of_units(u) {
        return Some(Some(i));
    }
    // A number's text starts with a digit, `-`, `I` (Infinity) or `N` (NaN).
    if u.is_empty() || !matches!(u.at(0), 0x30..=0x39 | 0x2D | 0x49 | 0x4E) {
        return None;
    }
    if u.len() == 2 && u.at(0) == 0x2D && u.at(1) == 0x30 {
        return Some(None);
    }
    let n = convert::string_to_number(u);
    let text = convert::display(Value::number(n));
    let same = text.len() == u.len() && text.bytes().enumerate().all(|(i, b)| u.at(i) == b as u16);
    same.then_some(None)
}

/// `t[key]` for a key that is numeric (`numeric_key`): `Some` (the element, undefined past the
/// end and for a number that is no index), `None` for any other key (a named property: the
/// caller's lookup).
#[inline]
pub(crate) unsafe fn get_elem(t: *const Typed, key: Value) -> Option<Value> {
    unsafe {
        Some(match numeric_key(key)? {
            Some(i) if i < (*t).len => load(t, i as usize),
            _ => Value::UNDEFINED,
        })
    }
}

/// `t[key] = v` for a key that is numeric (`numeric_key`): `Some(UNDEFINED)` once written (or
/// ignored, past the end or for a number that is no index), `Some(EXCEPTION)` when ToNumber of
/// `v` threw, `None` for any other key.
#[inline]
pub(crate) unsafe fn set_elem(js: Js, t: *mut Typed, key: Value, v: Value) -> Option<Value> {
    unsafe {
        // A number that is no index is converted all the same, then ignored.
        let i = numeric_key(key)?.unwrap_or(u32::MAX);
        let f = match v.to_f64() {
            Some(f) => f,
            None => match convert::to_number(js, v) {
                Ok(f) => f,
                Err(_) => return Some(Value::EXCEPTION),
            },
        };
        // The conversion may have run JS; the array's length is fixed, so the index still holds.
        if i < (*t).len {
            store(t, i as usize, f);
        }
        Some(Value::UNDEFINED)
    }
}

/// What a typed array has that is no element and no property of its prototype (owned).
pub(crate) unsafe fn named(t: *const Typed, atom: u32) -> Option<Value> {
    unsafe {
        let size = Elem::of((*t).obj.hdr.a).size();
        Some(match atom {
            ATOM_LENGTH => Value::int((*t).len as i32),
            rt::ATOM_BYTE_LENGTH => Value::integer(((*t).len as usize * size) as i64),
            rt::ATOM_BYTE_OFFSET => Value::int((*t).offset as i32),
            rt::ATOM_BUFFER => {
                incref((*t).buffer);
                (*t).buffer
            }
            // A name that is a number's text: the element, or nothing (`numeric_key`).
            _ => match numeric_atom(atom)? {
                Some(i) if i < (*t).len => load(t, i as usize),
                _ => Value::UNDEFINED,
            },
        })
    }
}
