//! Typed arrays and the buffers they view.
//!
//! An `ArrayBuffer` is a host object (`object::alloc_host`) whose data is a `Buffer`: a block of
//! bytes of a fixed length, zeroed, or the host's memory (`buffer_external`), or the bytes in a
//! typed array's cell (below). A typed array is a cell of its own kind (`Typed`) that holds a
//! pointer to its bytes: the element paths (`get_elem`, `set_elem`, asked by the generic element
//! paths before anything else) read and write there with no conversion but the element's own.
//!
//! **Where the bytes are.** A typed array made with bytes of its own (`new Float32Array(16)`,
//! `from`, `of`, `slice`, `map`: `new_own`) keeps them in its own cell, after the struct, when
//! they fit the size classes (`OWN_MAX` bytes): one allocation of the size classes makes the
//! array and one free drops it, with no buffer object at all (`hdr.b` has `OWN_BYTES`, `buffer`
//! is undefined). Its `ArrayBuffer` is made the first time the program asks for it (`buffer`,
//! `subarray`, a `DataView` of it: `buffer_of`), over the same bytes, and kept from then on (the
//! array holds a count on it, so `buffer` is the same object every time). A larger one, and a
//! view of a buffer the program made, has its buffer from the start, as before.
//!
//! **Bytes never move.** The engine promises that a buffer's bytes stay where they are for as
//! long as the buffer lives (the C API's and the embedding API's raw pointers, compiled code's
//! pointer read once at a function's entry). A cell never moves, so bytes in one stay put; what
//! needs care is the cell's life once a buffer was made over them, since the buffer may outlive
//! the array (`t.buffer` kept, `t` dropped). Then the two share the cell (`LENT`): the array's
//! free leaves it to the buffer, its kind changed to `KIND_BYTES`, which the heap walk passes
//! over, and the buffer's drop frees it; a buffer that goes first (the collector empties dead
//! cells in any order) only clears `LENT`, and the array's free frees its cell. No count goes
//! from the buffer to the array, so the two make no cycle.
//!
//! A typed array's `length`, `byteLength`, `byteOffset` and `buffer` are answered here
//! (`named`), its methods are its prototype's (one prototype per element type; its shape grows
//! from the empty one of that prototype, with no inline slots: named properties are in its
//! overflow array, at the offset every kind has it). A read past the end is
//! undefined and a write past the end does nothing, as in JS. Elements are in the machine's
//! byte order.
//!
//! **The BigInts' types** (`BigInt64Array`, `BigUint64Array`: `Elem::is_bigint`) hold 64-bit
//! words. A read makes a BigInt in its small form (`bigint::of_word`: one cell, out of line), a
//! store converts with ToBigInt and keeps the low 64 bits (`bigint::low_word`), so the two types
//! differ only in how a read sees the word. No number's path takes them: `load_f64`, `load_i32`,
//! `store_f64` and `store_i32` refuse them (a guarded instruction misses, a fast path falls to the
//! generic one, which converts and raises as JS does), and `storable` keeps the elements of one
//! content type out of an array of the other.

use crate::js::Js;
use crate::object::{Header, Obj, decref, decref_if_heap, host_data, incref};
use crate::rt::{self, ATOM_LENGTH, Shape};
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
    /// `BigInt64Array`: its elements are BigInts, not numbers (`is_bigint`).
    BigInt64,
    BigUint64,
}

impl Elem {
    /// Every element type, in the order of their numbers.
    pub const ALL: [Elem; 11] = [
        Elem::Int8,
        Elem::Uint8,
        Elem::Uint8Clamped,
        Elem::Int16,
        Elem::Uint16,
        Elem::Int32,
        Elem::Uint32,
        Elem::Float32,
        Elem::Float64,
        Elem::BigInt64,
        Elem::BigUint64,
    ];

    /// The bytes of one element.
    pub const fn size(self) -> usize {
        match self {
            Elem::Int8 | Elem::Uint8 | Elem::Uint8Clamped => 1,
            Elem::Int16 | Elem::Uint16 => 2,
            Elem::Int32 | Elem::Uint32 | Elem::Float32 => 4,
            Elem::Float64 | Elem::BigInt64 | Elem::BigUint64 => 8,
        }
    }

    /// Whether the elements are BigInts (the content type BigInt): a store converts with ToBigInt
    /// and keeps the low 64 bits; an array of this content type and one of the other never meet
    /// (a TypeError where one would take the other's elements).
    #[inline(always)]
    pub const fn is_bigint(self) -> bool {
        matches!(self, Elem::BigInt64 | Elem::BigUint64)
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
            Elem::BigInt64 => "BigInt64Array",
            Elem::BigUint64 => "BigUint64Array",
        }
    }

    fn of(byte: u8) -> Elem {
        debug_assert!(byte <= Elem::BigUint64 as u8);
        // SAFETY: `hdr.a` of a `Typed` was written from an `Elem`.
        unsafe { core::mem::transmute(byte) }
    }
}

/// Whose bytes a `Buffer` has.
enum Owner {
    /// A box of the buffer's own.
    Own,
    /// The host's memory, given back with `release(opaque)` when the buffer is freed.
    Host(crate::host::Finalizer, *mut core::ffi::c_void),
    /// The cell of the typed array they are in (`buffer_of`), which the two share (the module
    /// comment).
    Cell(*mut Typed),
}

/// An ArrayBuffer's data: `len` bytes at `data`, and whose they are.
pub(crate) struct Buffer {
    data: *mut u8,
    len: usize,
    owner: Owner,
}

impl Buffer {
    fn own(bytes: Box<[u8]>) -> Buffer {
        let len = bytes.len();
        Buffer { data: Box::into_raw(bytes) as *mut u8, len, owner: Owner::Own }
    }

    fn bytes(&mut self) -> &mut [u8] {
        // SAFETY: `data` is good for `len` bytes while the buffer lives (`own`, or the host's
        // promise in `buffer_external`); `&mut self` is the one way to them from here.
        unsafe { core::slice::from_raw_parts_mut(self.data, self.len) }
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        match self.owner {
            // SAFETY: the bytes are the box `own` took apart.
            Owner::Own => drop(unsafe { Box::from_raw(core::ptr::slice_from_raw_parts_mut(self.data, self.len)) }),
            Owner::Host(release, opaque) => unsafe { release(opaque) },
            // SAFETY: a cell with `LENT` is freed by the last of the array and its buffer, so it is
            // still there: the array's (it lives: the collector empties this buffer before it frees
            // the array) or the array's bytes alone (`KIND_BYTES`, the array freed).
            Owner::Cell(t) => unsafe {
                if (*t).obj.hdr.kind == KIND_BYTES {
                    rt::free(t as *mut u8, TYPED_HEAD + self.len);
                } else {
                    (*t).obj.hdr.b &= !LENT;
                }
            },
        }
    }
}

/// A typed array: `len` elements of the type in `hdr.a`, at `data`. `hdr.b` has `OWN_BYTES` when
/// they are in its own cell (the module comment), and `LENT` once a buffer was made over them.
#[repr(C)]
pub(crate) struct Typed {
    pub obj: Obj,
    /// Null: it has no properties of its own (the field is where every object's is).
    pub extra: *mut Value,
    data: *mut u8,
    pub len: u32,
    /// Where `data` starts in the buffer, in bytes.
    offset: u32,
    /// Owned: the ArrayBuffer object `data` points into; undefined for an array whose bytes are
    /// its own until the program asks for its buffer (`buffer_of`).
    buffer: Value,
}

// Its named properties are where every kind's are (`object::Object::extra`).
const _: () = assert!(core::mem::offset_of!(Typed, extra) == crate::object::EXTRA);

/// Where a typed array's own bytes start in its cell: they follow the struct, at the next 16
/// bytes (the struct's own size on a 64-bit target; 40 bytes rounded up to 48 on a 32-bit one).
pub(crate) const TYPED_HEAD: usize = size_of::<Typed>().next_multiple_of(16);
#[cfg(target_pointer_width = "64")]
const _: () = assert!(TYPED_HEAD == size_of::<Typed>());

/// The most bytes a typed array keeps in its own cell: the cell stays within the size classes.
pub const OWN_MAX: usize = rt::MAX_SMALL - TYPED_HEAD;

/// `hdr.b` of a typed array: its bytes are in its own cell, after the struct, and they are all
/// its view (`offset` 0).
pub(crate) const OWN_BYTES: u8 = 1;
/// `hdr.b`: a buffer was made over the bytes in its cell, which it shares with the array.
pub(crate) const LENT: u8 = 2;

/// The kind of the cell of a typed array that is gone while the buffer made over its bytes lives
/// (the module comment): it holds no value, the heap walk passes over it, the buffer frees it.
pub(crate) const KIND_BYTES: u8 = 12;

/// Where compiled code finds a typed array's data and its length (`interp/jit`).
#[cfg(feature = "jit")]
pub(crate) const DATA_OFFSET: usize = core::mem::offset_of!(Typed, data);
#[cfg(feature = "jit")]
pub(crate) const LEN_OFFSET: usize = core::mem::offset_of!(Typed, len);
#[cfg(feature = "jit")]
pub(crate) const BUFFER_OFFSET: usize = core::mem::offset_of!(Typed, buffer);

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

/// A new buffer's data: `len` zero bytes. `None` when the system refuses them: a size the program
/// chose (`new ArrayBuffer(n)`, `new Float64Array(n)`), whose maker raises V8's RangeError
/// ("Array buffer allocation failed", `ALLOCATION_FAILED`).
pub(crate) fn buffer(len: usize) -> Option<Buffer> {
    if len == 0 {
        return Some(Buffer::own(Box::new([])));
    }
    let layout = std::alloc::Layout::array::<u8>(len).ok()?;
    // SAFETY: a layout of `len` > 0 bytes.
    let p = unsafe { std::alloc::alloc_zeroed(layout) };
    if p.is_null() {
        return None;
    }
    // SAFETY: `len` zeroed bytes of the global allocator, with the layout a `Box<[u8]>` of that
    // length frees them with.
    Some(Buffer::own(unsafe { Box::from_raw(core::ptr::slice_from_raw_parts_mut(p, len)) }))
}

/// The message of the RangeError of a buffer the system refused (V8's).
pub const ALLOCATION_FAILED: &str = "Array buffer allocation failed";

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
    Buffer { data, len, owner: Owner::Host(release, opaque) }
}

/// Where the bytes of the ArrayBuffer `v` are and how many, when it is one: no reference to them
/// is made here, so a host may hold views of its own while it asks.
pub(crate) unsafe fn buffer_bytes(v: Value) -> Option<(*mut u8, usize)> {
    unsafe { host_data(v)?.downcast_mut::<Buffer>().map(|b| (b.data, b.len)) }
}

/// The bytes of the buffer `v` is or views: an ArrayBuffer's own, a typed array's buffer's (all of
/// them, not only the view's), as `buffer_bytes`. Those of an array whose bytes are its own are
/// the ones its buffer has, made or not.
#[inline]
pub(crate) unsafe fn extent(v: Value) -> Option<(*mut u8, usize)> {
    unsafe {
        match as_typed(v) {
            Some(t) if (*t).buffer == Value::UNDEFINED => Some(((*t).data, own_bytes(t))),
            Some(t) => {
                // A typed array's buffer is an ArrayBuffer (`new` takes no other, `fresh` and
                // `buffer_of` make one), whose data is a `Buffer` while it lives: read with no
                // test of its type.
                let b = crate::object::host_data_as::<Buffer>((*t).buffer);
                Some(((*b).data, (*b).len))
            }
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
/// `offset`, of the empty shape `shape` (its prototype's: `realm::typed_shape`). `None` when
/// `buffer` is no ArrayBuffer, the offset is not a multiple of the element size or the view does
/// not fit.
pub(crate) unsafe fn new(shape: *mut Shape, elem: Elem, buffer: Value, offset: usize, len: usize) -> Option<Value> {
    unsafe {
        let b = host_data(buffer)?.downcast_mut::<Buffer>()?;
        let end = len.checked_mul(elem.size())?.checked_add(offset)?;
        if offset % elem.size() != 0 || end > b.len {
            return None;
        }
        incref(buffer);
        let t = rt::alloc(TYPED_HEAD) as *mut Typed;
        t.write(Typed {
            obj: Obj { hdr: Header { rc: 1, kind: KIND_TYPED, a: elem as u8, b: 0, c: 0 }, shape },
            extra: core::ptr::null_mut(),
            data: b.data.add(offset),
            len: len as u32,
            offset: offset as u32,
            buffer,
        });
        Some(Value::object(t as *const Header))
    }
}

/// A new typed array of `len` zero elements of `elem` whose bytes are its own, in its cell (the
/// module comment), of the empty shape `shape`. `None` when they do not fit (more than `OWN_MAX`
/// bytes): the caller makes a buffer for them.
#[inline]
pub(crate) unsafe fn new_own(shape: *mut Shape, elem: Elem, len: usize) -> Option<Value> {
    unsafe {
        let bytes = len.checked_mul(elem.size())?;
        if bytes > OWN_MAX {
            return None;
        }
        let t = rt::alloc(TYPED_HEAD + bytes) as *mut Typed;
        let data = (t as *mut u8).add(TYPED_HEAD);
        t.write(Typed {
            obj: Obj { hdr: Header { rc: 1, kind: KIND_TYPED, a: elem as u8, b: OWN_BYTES, c: 0 }, shape },
            extra: core::ptr::null_mut(),
            data,
            len: len as u32,
            offset: 0,
            buffer: Value::UNDEFINED,
        });
        core::ptr::write_bytes(data, 0, bytes);
        Some(Value::object(t as *const Header))
    }
}

/// `new_own` of the elements `bytes` (a whole number of them) in place of zeros.
#[inline(always)]
pub(crate) unsafe fn new_own_copy(shape: *mut Shape, elem: Elem, bytes: &[u8]) -> Option<Value> {
    unsafe {
        if bytes.len() > OWN_MAX {
            return None;
        }
        let t = rt::alloc(TYPED_HEAD + bytes.len()) as *mut Typed;
        let data = (t as *mut u8).add(TYPED_HEAD);
        t.write(Typed {
            obj: Obj { hdr: Header { rc: 1, kind: KIND_TYPED, a: elem as u8, b: OWN_BYTES, c: 0 }, shape },
            extra: core::ptr::null_mut(),
            data,
            len: (bytes.len() / elem.size()) as u32,
            offset: 0,
            buffer: Value::UNDEFINED,
        });
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), data, bytes.len());
        Some(Value::object(t as *const Header))
    }
}

/// A new typed array of `len` zero elements of `elem` (at most `MAX_BYTES` bytes of them) whose
/// bytes are its own, of the empty shape `shape`: in its cell when they fit (`new_own`), else over
/// a new ArrayBuffer of the realm's. `None` when the system refuses the buffer's bytes (`buffer`),
/// or when they would be more than `MAX_BYTES` (a host's length: a 32-bit `usize` would wrap).
pub(crate) unsafe fn fresh(shape: *mut Shape, elem: Elem, len: usize) -> Option<Value> {
    unsafe {
        let bytes = len.checked_mul(elem.size()).filter(|&b| b <= MAX_BYTES)?;
        if let Some(t) = new_own(shape, elem, len) {
            return Some(t);
        }
        let proto = crate::realm::intrinsic_prototype(crate::native::Intrinsic::ArrayBufferPrototype).expect("the realm has no ArrayBuffer");
        let data: crate::object::HostData = Box::new(buffer(bytes)?);
        let b = crate::object::alloc_host(rt::root_shape(proto.ptr(), crate::realm::INSTANCE_SLOTS), data);
        let t = new(shape, elem, b, 0, len).expect("a view of a buffer made for it");
        decref(b);
        Some(t)
    }
}

/// A new typed array of `elem` (of the empty shape `shape`) holding the elements of `src`
/// converted (`store_source`), when they can be read at once: every element what the type stores
/// with no code run (`storable`), at most `MAX_BYTES` of them, and (`iterated`) iterating the
/// source `x` runs no code (`realm::plain_iteration`). `None` otherwise, with nothing made.
pub(crate) unsafe fn from_numbers(shape: *mut Shape, elem: Elem, x: Value, iterated: bool) -> Option<Value> {
    unsafe {
        let src = source_of(x)?;
        if elem.is_bigint() {
            return from_bigints(shape, elem, x, src, iterated);
        }
        if src.len() > MAX_BYTES / elem.size() || (iterated && !crate::realm::plain_iteration(x)) || !numbers(src) {
            return None;
        }
        // No memory for it: nothing made, and the caller's generic path raises the RangeError.
        let t = fresh(shape, elem, src.len())?;
        // Nothing between: the source is as it was read.
        store_source(t.ptr::<Typed>(), 0, src);
        Some(t)
    }
}

/// `from_numbers` for the BigInts' types, out of line: the numbers' path keeps its registers.
#[cold]
#[inline(never)]
unsafe fn from_bigints(shape: *mut Shape, elem: Elem, x: Value, src: Source, iterated: bool) -> Option<Value> {
    unsafe {
        if src.len() > MAX_BYTES / elem.size() || (iterated && !crate::realm::plain_iteration(x)) || !storable(elem, src) {
            return None;
        }
        let t = fresh(shape, elem, src.len())?;
        store_source(t.ptr::<Typed>(), 0, src);
        Some(t)
    }
}

/// A new array of the elements of the typed array `x`, each as reading it gives it (`load`), when
/// iterating `x` runs no code (`realm::plain_iteration`): what `Array.from(x)` makes of it, at
/// once. `None` otherwise.
pub(crate) unsafe fn to_array(x: Value) -> Option<Value> {
    unsafe {
        let t = as_typed(x)?;
        if !crate::realm::plain_iteration(x) {
            return None;
        }
        let a = crate::object::new_array_with((*t).len as usize, |i| load(t, i));
        Some(Value::object(a as *const Header))
    }
}

/// The bytes of a typed array whose bytes are its own: its cell's size is the struct and these.
#[inline(always)]
unsafe fn own_bytes(t: *const Typed) -> usize {
    unsafe { (*t).len as usize * Elem::of((*t).obj.hdr.a).size() }
}

/// The ArrayBuffer `t` views (borrowed): for an array whose bytes are its own and whose buffer was
/// never asked for, one made now over those bytes (an instance of the realm's `ArrayBuffer`),
/// which the array keeps from then on (the module comment).
pub(crate) unsafe fn buffer_of(t: *mut Typed) -> Value {
    unsafe {
        if (*t).buffer == Value::UNDEFINED {
            let len = own_bytes(t);
            let data: crate::object::HostData = Box::new(Buffer { data: (*t).data, len, owner: Owner::Cell(t) });
            let proto = crate::realm::intrinsic_prototype(crate::native::Intrinsic::ArrayBufferPrototype);
            let proto = proto.map_or(core::ptr::null_mut(), |p| p.ptr::<Obj>());
            (*t).buffer = crate::object::alloc_host(rt::root_shape(proto, crate::realm::INSTANCE_SLOTS), data);
            (*t).obj.hdr.b |= LENT;
        }
        (*t).buffer
    }
}

/// Frees a typed array's cell (`object::free_one`): its named properties, the count on its
/// prototype when its shape holds one (`Object.setPrototypeOf`), its buffer. A cell whose bytes a
/// buffer still holds stays, as those bytes, for the buffer to free (the module comment).
pub(crate) unsafe fn free(h: *mut Header) {
    unsafe {
        crate::object::release_function_props(h);
        let t = h as *mut Typed;
        let buffer = (*t).buffer;
        match (*h).b & (OWN_BYTES | LENT) {
            0 => {
                rt::free(h as *mut u8, TYPED_HEAD);
                decref(buffer);
            }
            OWN_BYTES => {
                // No buffer was made, or the collector emptied it already (it is still an object).
                rt::free(h as *mut u8, TYPED_HEAD + own_bytes(t));
                decref_if_heap(buffer);
            }
            _ => {
                (*h).kind = KIND_BYTES;
                (*h).rc = 0;
                decref(buffer);
            }
        }
    }
}

/// The typed array `v` is, if it is one.
#[inline(always)]
pub(crate) unsafe fn as_typed(v: Value) -> Option<*mut Typed> {
    unsafe { (v.is_object() && (*v.ptr::<Header>()).kind == KIND_TYPED).then(|| v.ptr::<Typed>()) }
}

/// The element type of the typed array `t`.
#[inline(always)]
pub(crate) unsafe fn elem_of(t: *const Typed) -> Elem {
    unsafe { Elem::of((*t).obj.hdr.a) }
}

/// The element type of the typed array `v`, where its elements are and how many.
#[inline]
pub(crate) unsafe fn data(v: Value) -> Option<(Elem, *mut u8, usize)> {
    unsafe { as_typed(v).map(|t| (Elem::of((*t).obj.hdr.a), (*t).data, (*t).len as usize)) }
}

/// Where the elements of `v` are and how many, when it is a typed array whose element type is
/// `elem` or `also` (`Elem`'s numbers): the cell's kind and type read as one half-word.
#[inline(always)]
pub(crate) unsafe fn data_of(v: Value, elem: u8, also: u8) -> Option<(*mut u8, usize)> {
    unsafe {
        if !v.is_object() {
            return None;
        }
        let t = v.ptr::<Typed>();
        // `Header`'s `kind` and `a`, one after the other (`repr(C)`).
        let kind = ((&raw const (*t).obj.hdr.kind) as *const u16).read();
        let want = |e: u8| u16::from_ne_bytes([KIND_TYPED, e]);
        (kind == want(elem) || kind == want(also)).then(|| ((*t).data, (*t).len as usize))
    }
}

/// The element type and the length of the typed array `v`.
pub(crate) unsafe fn info(v: Value) -> Option<(Elem, usize)> {
    unsafe { as_typed(v).map(|t| (Elem::of((*t).obj.hdr.a), (*t).len as usize)) }
}

/// Element `i` (below the length) as a value (owned: a BigInt's element is a new cell): the generic
/// element read's fast path.
#[inline(always)]
pub(crate) unsafe fn load_value(t: *const Typed, i: usize) -> Value {
    unsafe { load(t, i) }
}

/// Element `i` (below the length) as a value, owned: a number, or for the BigInts' types a BigInt
/// in its small form (`bigint::of_word`, out of line).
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
            Elem::BigInt64 => crate::bigint::of_word((p as *const u64).read_unaligned(), true),
            Elem::BigUint64 => crate::bigint::of_word((p as *const u64).read_unaligned(), false),
        }
    }
}

/// Element `i` (below the length) as a double: what the guarded read `GetTypedF` gives. `None`
/// for the BigInts' types, whose elements are no numbers: the read misses, and the code as written
/// meets the BigInt.
#[inline(always)]
pub(crate) unsafe fn load_f64(t: *const Typed, i: usize) -> Option<f64> {
    unsafe {
        let p = (*t).data.add(i * Elem::of((*t).obj.hdr.a).size());
        Some(match Elem::of((*t).obj.hdr.a) {
            Elem::Int8 => *(p as *const i8) as f64,
            Elem::Uint8 | Elem::Uint8Clamped => *p as f64,
            Elem::Int16 => (p as *const i16).read_unaligned() as f64,
            Elem::Uint16 => (p as *const u16).read_unaligned() as f64,
            Elem::Int32 => (p as *const i32).read_unaligned() as f64,
            Elem::Uint32 => (p as *const u32).read_unaligned() as f64,
            Elem::Float32 => (p as *const f32).read_unaligned() as f64,
            Elem::Float64 => (p as *const f64).read_unaligned(),
            Elem::BigInt64 | Elem::BigUint64 => return None,
        })
    }
}

/// Element `i` (below the length) as an int32, for the element types whose values are int32s
/// (`None` for `Uint32`, the floats and the BigInts' types): what the guarded read `GetTypedW`
/// gives.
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
            Elem::Uint32 | Elem::Float32 | Elem::Float64 | Elem::BigInt64 | Elem::BigUint64 => return None,
        })
    }
}

/// Writes the double `f` to element `i` (below the length), as a write of the number does: the
/// guarded write `SetTypedF`. `false`, with nothing written, for the BigInts' types (a number is
/// ToBigInt's TypeError there: the generic write's to raise).
#[inline(always)]
pub(crate) unsafe fn store_f64(t: *mut Typed, i: usize, f: f64) -> bool {
    unsafe { store(t, i, f) }
}

/// Writes the int32 `n` to element `i` (below the length), as a write of the number does: the
/// guarded write `SetTypedW`. `false`, with nothing written, for the BigInts' types.
#[inline(always)]
pub(crate) unsafe fn store_i32(t: *mut Typed, i: usize, n: i32) -> bool {
    unsafe {
        let elem = Elem::of((*t).obj.hdr.a);
        let p = (*t).data.add(i * elem.size());
        match elem {
            Elem::Int8 | Elem::Uint8 => *p = n as u8,
            Elem::Int16 | Elem::Uint16 => (p as *mut u16).write_unaligned(n as u16),
            Elem::Int32 | Elem::Uint32 => (p as *mut u32).write_unaligned(n as u32),
            _ => return store(t, i, n as f64),
        }
        true
    }
}

/// Writes the number `f` to element `i` (below the length), converted as the element type
/// converts (modulo 2^n for the integers, clamped and rounded to even for `Uint8Clamped`): `true`;
/// `false`, with nothing written, for the BigInts' types.
#[inline(always)]
unsafe fn store(t: *mut Typed, i: usize, f: f64) -> bool {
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
            Elem::BigInt64 | Elem::BigUint64 => return false,
        }
        true
    }
}

/// Writes the 64-bit word `w` to element `i` (below the length) of an array of the BigInts' types:
/// the low bits of a BigInt, which both types keep as they are (ToBigInt64 and ToBigUint64 wrap
/// modulo 2^64).
#[inline(always)]
pub(crate) unsafe fn store_word(t: *mut Typed, i: usize, w: u64) {
    unsafe {
        debug_assert!(Elem::of((*t).obj.hdr.a).is_bigint());
        ((*t).data as *mut u64).add(i).write_unaligned(w);
    }
}

/// The number of `Uint8ClampedArray` a number stores: NaN 0, clamped, rounded to even.
#[inline(always)]
fn clamped(f: f64) -> u8 {
    if f.is_nan() { 0 } else { f.clamp(0.0, 255.0).round_ties_even() as u8 }
}

/// A number as a source holds it: an int32 (converted with no trip through a double, to the same
/// bits) or a double.
#[derive(Clone, Copy)]
enum Num {
    I(i32),
    F(f64),
}

impl Num {
    #[inline(always)]
    fn of(v: Value) -> Option<Num> {
        if v.is_int() {
            Some(Num::I(v.as_int()))
        } else if v.is_double() {
            Some(Num::F(v.as_double()))
        } else {
            None
        }
    }

    /// ToInt32: an int32 is itself.
    #[inline(always)]
    fn int(self) -> i32 {
        match self {
            Num::I(n) => n,
            Num::F(f) => crate::number::to_int32(f),
        }
    }
}

/// Writes `n` numbers into `t` from element `at` (the elements are there), each as `get(i)` gives
/// it, converted as the element type converts a number (`store`): one loop per element type. `get`
/// gives `None` for a value that is no number, which stops the writing there: `false`, with the
/// elements before it written.
#[inline(always)]
unsafe fn store_run(t: *mut Typed, at: usize, n: usize, get: impl Fn(usize) -> Option<Num>) -> bool {
    unsafe {
        let elem = Elem::of((*t).obj.hdr.a);
        let p = (*t).data.add(at * elem.size());
        macro_rules! run {
            ($ty:ty, $conv:expr) => {{
                let conv = $conv;
                for i in 0..n {
                    let Some(x) = get(i) else { return false };
                    (p as *mut $ty).add(i).write_unaligned(conv(x));
                }
            }};
        }
        match elem {
            Elem::Int8 | Elem::Uint8 => run!(u8, |x: Num| x.int() as u8),
            Elem::Uint8Clamped => run!(u8, |x| match x {
                Num::I(n) => n.clamp(0, 255) as u8,
                Num::F(f) => clamped(f),
            }),
            Elem::Int16 | Elem::Uint16 => run!(u16, |x: Num| x.int() as u16),
            Elem::Int32 | Elem::Uint32 => run!(u32, |x: Num| x.int() as u32),
            // An int32 rounds to a float once, as through its double (which is exact).
            Elem::Float32 => run!(f32, |x| match x {
                Num::I(n) => n as f32,
                Num::F(f) => f as f32,
            }),
            Elem::Float64 => run!(f64, |x| match x {
                Num::I(n) => n as f64,
                Num::F(f) => f,
            }),
            // No number is a BigInt's (`storable`).
            Elem::BigInt64 | Elem::BigUint64 => return false,
        }
        true
    }
}

/// Where a source of numbers read at once has them (`source_of`).
#[derive(Clone, Copy)]
pub(crate) enum Source {
    /// A dense `f64[]` array's elements: doubles.
    Doubles(*const f64, usize),
    /// A dense `i32[]` array's elements: int32s.
    Ints(*const Value, usize),
    /// An array without holes: values, which may be anything.
    Values(*const Value, usize),
    /// A typed array.
    Typed(*const Typed),
}

impl Source {
    pub(crate) fn len(self) -> usize {
        match self {
            Source::Doubles(_, n) | Source::Ints(_, n) | Source::Values(_, n) => n,
            Source::Typed(t) => unsafe { (*t).len as usize },
        }
    }
}

/// `x` as a source of numbers read at once, when it is an array without holes (dense or
/// ordinary, closed or not: each element its own data property) or a typed array. Borrowed: good
/// while `x` lives and no code runs.
pub(crate) unsafe fn source_of(x: Value) -> Option<Source> {
    unsafe {
        if !x.is_object() {
            return None;
        }
        let h = x.ptr::<Header>();
        if crate::object::is_holeless_array(h) {
            let a = h as *const crate::object::Array;
            let n = (*a).len as usize;
            return Some(match (*h).a & crate::object::DENSE {
                crate::object::DENSE_F64 => Source::Doubles((*a).elems as *const f64, n),
                crate::object::DENSE_I32 => Source::Ints((*a).elems, n),
                _ => Source::Values((*a).elems, n),
            });
        }
        as_typed(x).map(|t| Source::Typed(t))
    }
}

/// Whether the elements of `src` can be written into an array of `elem` at once (`store_source`):
/// of the same content type, with nothing to convert that could run code or raise. For the
/// numbers' types: a typed array of numbers, a dense array, or an array whose every element is a
/// number (ToNumber of anything else may run the program's code, or is the slow path's to do).
/// For the BigInts' types: a typed array of BigInts, or an array whose every element is a BigInt
/// (a number there is ToBigInt's TypeError). A typed array of the other content type is the
/// caller's TypeError, or the slow path's.
#[inline(always)]
pub(crate) unsafe fn storable(elem: Elem, src: Source) -> bool {
    unsafe {
        if !elem.is_bigint() {
            return numbers(src);
        }
        match src {
            Source::Typed(s) => elem_of(s).is_bigint(),
            Source::Values(p, n) => (0..n).all(|i| (*p.add(i)).is_bigint()),
            Source::Doubles(..) | Source::Ints(..) => false,
        }
    }
}

/// `storable` for the numbers' types.
#[inline(always)]
unsafe fn numbers(src: Source) -> bool {
    unsafe {
        match src {
            Source::Values(p, n) => (0..n).all(|i| {
                let v = *p.add(i);
                v.is_int() || v.is_double()
            }),
            Source::Typed(s) => !elem_of(s).is_bigint(),
            Source::Doubles(..) | Source::Ints(..) => true,
        }
    }
}

/// Writes the elements of `src` (`storable` into `t`'s type) into `t` from element `at` (they
/// fit), converted as the element type converts each: what writing them one by one as values
/// does, to the bit (an element of a typed source is read as its value is, a NaN the canonical
/// one). A typed source whose bytes overlap `t`'s is read first, as `set` reads a source before it
/// writes. Between the BigInts' types an element's bits stay what they are (both wrap modulo
/// 2^64): their bytes are moved as one block, which reads an overlapping source first too.
pub(crate) unsafe fn store_source(t: *mut Typed, at: usize, src: Source) -> bool {
    unsafe {
        let n = src.len();
        match src {
            Source::Doubles(p, _) => store_run(t, at, n, |i| Some(Num::F(*p.add(i)))),
            Source::Ints(p, _) => store_run(t, at, n, |i| Some(Num::I((*p.add(i)).as_int()))),
            Source::Values(p, _) if elem_of(t).is_bigint() => {
                (0..n).for_each(|i| store_word(t, at + i, crate::bigint::low_word(*p.add(i))));
                true
            }
            Source::Values(p, _) => store_run(t, at, n, |i| Num::of(*p.add(i))),
            Source::Typed(s) if elem_of(s).is_bigint() => {
                core::ptr::copy((*s).data, (*t).data.add(at * 8), n * 8);
                true
            }
            Source::Typed(s) => {
                let read = |i: usize| match load_f64(s, i) {
                    Some(f) if !f.is_nan() => f,
                    _ => f64::NAN,
                };
                let size = Elem::of((*t).obj.hdr.a).size();
                let (dst, dst_end) = ((*t).data.add(at * size), (*t).data.add((at + n) * size));
                let (from, from_end) = ((*s).data as *mut u8, (*s).data.add(n * Elem::of((*s).obj.hdr.a).size()));
                if from < dst_end && dst < from_end {
                    let copy: Vec<f64> = (0..n).map(read).collect();
                    store_run(t, at, n, |i| Some(Num::F(copy[i])))
                } else {
                    store_run(t, at, n, |i| Some(Num::F(read(i))))
                }
            }
        }
    }
}

/// Sorts the elements of `t` in place in the order TypedArray's SortCompare gives without a
/// comparator: numeric, -0 before +0, NaN last; for the BigInts' types by the value of the word.
/// Runs no code.
///
/// Each element becomes an unsigned key of its width whose order is that order (a signed
/// integer's sign bit flipped; a float's every bit flipped when it is negative, its sign bit set
/// otherwise, a NaN the largest key), the keys are sorted, and each is written back as its
/// element. Elements that compare equal have the same bits (a NaN is written back as the canonical
/// one, what reading it as a value and writing that back stores, as the spec's sort does), so the
/// order among them cannot be seen and the sort need not be stable.
pub(crate) unsafe fn sort_default(t: *mut Typed) {
    unsafe {
        let (p, n) = ((*t).data, (*t).len as usize);
        match elem_of(t) {
            Elem::Int8 => sort_words::<u8>(p, n, |w| w ^ 0x80, |k| k ^ 0x80),
            Elem::Uint8 | Elem::Uint8Clamped => sort_words::<u8>(p, n, |w| w, |k| k),
            Elem::Int16 => sort_words::<u16>(p, n, |w| w ^ 0x8000, |k| k ^ 0x8000),
            Elem::Uint16 => sort_words::<u16>(p, n, |w| w, |k| k),
            Elem::Int32 => sort_words::<u32>(p, n, |w| w ^ 1 << 31, |k| k ^ 1 << 31),
            Elem::Uint32 => sort_words::<u32>(p, n, |w| w, |k| k),
            Elem::Float32 => sort_words::<u32>(
                p,
                n,
                |w| if f32::from_bits(w).is_nan() { u32::MAX } else if w >> 31 == 1 { !w } else { w | 1 << 31 },
                |k| if k == u32::MAX { (f64::NAN as f32).to_bits() } else if k >> 31 == 1 { k & !(1 << 31) } else { !k },
            ),
            Elem::Float64 => sort_words::<u64>(
                p,
                n,
                |w| if f64::from_bits(w).is_nan() { u64::MAX } else if w >> 63 == 1 { !w } else { w | 1 << 63 },
                |k| if k == u64::MAX { f64::NAN.to_bits() } else if k >> 63 == 1 { k & !(1 << 63) } else { !k },
            ),
            Elem::BigInt64 => sort_words::<u64>(p, n, |w| w ^ 1 << 63, |k| k ^ 1 << 63),
            Elem::BigUint64 => sort_words::<u64>(p, n, |w| w, |k| k),
        }
    }
}

/// An element's bits as `sort_default` sorts them.
trait Word: Copy + Ord + Default {
    const BYTES: usize;
    /// Byte `i` (0 the least significant), as an index.
    fn byte(self, i: usize) -> usize;
    unsafe fn read(p: *const u8) -> Self;
    unsafe fn write(self, p: *mut u8);
}

macro_rules! word {
    ($($t:ty),*) => {$(
        impl Word for $t {
            const BYTES: usize = size_of::<$t>();
            #[inline(always)]
            fn byte(self, i: usize) -> usize {
                (self >> (8 * i)) as u8 as usize
            }
            #[inline(always)]
            unsafe fn read(p: *const u8) -> $t {
                unsafe { (p as *const $t).read_unaligned() }
            }
            #[inline(always)]
            unsafe fn write(self, p: *mut u8) {
                unsafe { (p as *mut $t).write_unaligned(self) }
            }
        }
    )*};
}
word!(u8, u16, u32, u64);

/// The `n` elements at `p` (unaligned, a view's bytes may be anywhere) sorted by their keys:
/// `key` of each element's bits, sorted, written back through `back`.
unsafe fn sort_words<W: Word>(p: *mut u8, n: usize, key: impl Fn(W) -> W, back: impl Fn(W) -> W) {
    unsafe {
        let mut keys: Vec<W> = (0..n).map(|i| key(W::read(p.add(i * W::BYTES)))).collect();
        radix_sort(&mut keys);
        for (i, k) in keys.iter().enumerate() {
            back(*k).write(p.add(i * W::BYTES));
        }
    }
}

/// Sorts `keys` ascending: a least-significant-digit radix sort on bytes, each pass stable (a pass
/// on a byte every key has the same is skipped: an `Int32Array` of small numbers takes one or two),
/// or `sort_unstable` when there are few.
fn radix_sort<W: Word>(keys: &mut Vec<W>) {
    let n = keys.len();
    if n < 256 {
        keys.sort_unstable();
        return;
    }
    // Every byte's digits counted in one pass over the keys.
    let mut counts = vec![[0usize; 256]; W::BYTES];
    for &k in keys.iter() {
        for (b, c) in counts.iter_mut().enumerate() {
            c[k.byte(b)] += 1;
        }
    }
    let mut out = vec![W::default(); n];
    for (b, c) in counts.iter().enumerate() {
        if c.contains(&n) {
            continue;
        }
        let mut at = [0usize; 256];
        let mut sum = 0;
        for (d, &count) in c.iter().enumerate() {
            at[d] = sum;
            sum += count;
        }
        for &k in keys.iter() {
            let d = k.byte(b);
            out[at[d]] = k;
            at[d] += 1;
        }
        core::mem::swap(keys, &mut out);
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
/// ignored, past the end or for a number that is no index), `Some(EXCEPTION)` when the conversion
/// of `v` threw (ToNumber, or ToBigInt for the BigInts' types), `None` for any other key.
#[inline]
pub(crate) unsafe fn set_elem(js: Js, t: *mut Typed, key: Value, v: Value) -> Option<Value> {
    unsafe {
        // A number that is no index is converted all the same, then ignored.
        let i = numeric_key(key)?.unwrap_or(u32::MAX);
        if Elem::of((*t).obj.hdr.a).is_bigint() {
            return Some(set_bigint(js, t, i, v));
        }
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

/// `set_elem` of an array of the BigInts' types: ToBigInt of `v` (a number is its TypeError), its
/// low 64 bits written when `i` is below the length. `UNDEFINED`, or `EXCEPTION`.
#[inline(never)]
unsafe fn set_bigint(js: Js, t: *mut Typed, i: u32, v: Value) -> Value {
    unsafe {
        let w = if v.is_bigint() {
            crate::bigint::low_word(v)
        } else {
            match convert::to_bigint(js, v) {
                Ok(b) => {
                    let w = crate::bigint::low_word(b);
                    decref(b);
                    w
                }
                Err(_) => return Value::EXCEPTION,
            }
        };
        if i < (*t).len {
            store_word(t, i as usize, w);
        }
        Value::UNDEFINED
    }
}

/// Whether a typed array answers `atom` itself (`named`): its `length`, `byteLength`,
/// `byteOffset`, `buffer`, a number's text.
pub(crate) fn is_named(atom: u32) -> bool {
    matches!(atom, ATOM_LENGTH | rt::ATOM_BYTE_LENGTH | rt::ATOM_BYTE_OFFSET | rt::ATOM_BUFFER) || numeric_atom(atom).is_some()
}

/// What a typed array has that is no element and no property of its prototype (owned). Its
/// `buffer` is made when it has none yet (`buffer_of`).
pub(crate) unsafe fn named(t: *const Typed, atom: u32) -> Option<Value> {
    unsafe {
        let size = Elem::of((*t).obj.hdr.a).size();
        Some(match atom {
            ATOM_LENGTH => Value::int((*t).len as i32),
            rt::ATOM_BYTE_LENGTH => Value::integer(((*t).len as usize * size) as i64),
            rt::ATOM_BYTE_OFFSET => Value::int((*t).offset as i32),
            rt::ATOM_BUFFER => {
                let b = buffer_of(t as *mut Typed);
                incref(b);
                b
            }
            // A name that is a number's text: the element, or nothing (`numeric_key`).
            _ => match numeric_atom(atom)? {
                Some(i) if i < (*t).len => load(t, i as usize),
                _ => Value::UNDEFINED,
            },
        })
    }
}
