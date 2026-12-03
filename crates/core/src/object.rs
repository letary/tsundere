//! Heap objects: the common header, the reference count, and the object kinds.

use crate::native::NativeFn;
use crate::rt::{self, Shape};
use crate::value::Value;
use crate::vm::{Proto, Vm};
use std::alloc::{Layout, alloc, dealloc, realloc};

/// The result of a system allocation, which the VM cannot go on without.
#[inline(always)]
pub(crate) fn checked<T>(p: *mut T) -> *mut T {
    if p.is_null() {
        crate::vm::fatal("out of memory");
    }
    p
}

/// The layout of `n` values; one too large for the address space is out of memory too.
#[inline(always)]
pub(crate) fn values_layout(n: usize) -> Layout {
    match Layout::array::<Value>(n) {
        Ok(l) => l,
        Err(_) => crate::vm::fatal("out of memory"),
    }
}

pub(crate) const KIND_FREE: u8 = 0;
pub(crate) const KIND_CLOSURE: u8 = 1;
pub(crate) const KIND_NATIVE: u8 = 2;
pub(crate) const KIND_OBJECT: u8 = 3;
pub(crate) const KIND_ARRAY: u8 = 4;
pub(crate) const KIND_CELL: u8 = 5;
/// A string (`string/mod.rs`); a value tags it as a string, never as an object.
pub(crate) const KIND_STRING: u8 = 6;
/// A bound function (`Function.prototype.bind`, `func.rs`).
pub(crate) const KIND_BOUND: u8 = 7;
/// A getter / setter pair in an accessor property's slot. Tagged like a closure cell: never an
/// object, never a value a program sees.
pub(crate) const KIND_ACCESSOR: u8 = 8;

/// A proxy (`proxy.rs`): an object whose property operations are its handler's traps.
pub(crate) const KIND_PROXY: u8 = 9;

/// A function of any kind: what `typeof` calls "function", what a call accepts. A proxy of a
/// function is not one of these: it is called through `calls::call_other` (`is_callable`).
#[inline(always)]
pub(crate) fn is_function_kind(kind: u8) -> bool {
    matches!(kind, KIND_CLOSURE | KIND_NATIVE | KIND_BOUND)
}

/// IsCallable of an object: a function, or a proxy of something callable.
#[inline(always)]
pub(crate) unsafe fn is_callable(h: *const Header) -> bool {
    unsafe { is_function_kind((*h).kind) || ((*h).kind == KIND_PROXY && (*h).a != 0) }
}

/// A proxy: `new Proxy(target, handler)`. It has the shape of all proxies (no properties, no
/// prototype: `rt::proxy_shape`), which no inline cache is proved by, so every property
/// operation on it reaches a generic path, which asks `proxy.rs`. `hdr.a` = 1: the target is
/// callable; `hdr.b` = 1: revoked (the handler is null).
#[repr(C)]
pub(crate) struct Proxy {
    pub obj: Obj,
    /// The private fields a class put on the proxy itself (`interp/private.rs`), which move it
    /// to a child of the proxies' shape; null while it has none. No other property is a proxy's.
    pub extra: *mut Value,
    /// Owned: an object.
    pub target: Value,
    /// Owned: an object, null once the proxy is revoked.
    pub handler: Value,
}

/// Every heap cell starts with this. `a`, `b`, `c` are free bytes for the kind.
#[repr(C)]
pub(crate) struct Header {
    pub rc: u32,
    pub kind: u8,
    pub a: u8,
    pub b: u8,
    pub c: u8,
}

/// The prefix of everything a value tags as an object: an inline cache compares `shape` without
/// looking at the kind first.
#[repr(C)]
pub(crate) struct Obj {
    pub hdr: Header,
    pub shape: *const Shape,
}

/// A JS function. The fields the call path needs are copied out of the `Proto`, so a call reads
/// one cache line. `hdr.a` = parameter count, `hdr.b` = register count, `hdr.c` = captured cells,
/// which follow the struct.
///
/// Every kind of function has its own properties in `extra`, right after `Obj` as in a plain
/// object (`Object::extra`): a function's shapes have no inline slots (`rt::function_root`), so the
/// generic property code (`slot_value`, `put`) and the overflow-slot caches read a function's
/// properties as they read an object's.
#[repr(C)]
pub(crate) struct Closure {
    pub obj: Obj,
    /// The own properties (null until the first).
    pub extra: *mut Value,
    pub code: *const u32,
    pub k: *const Value,
    pub proto: *const Proto,
    /// Compiled code for the function, when a JIT made some.
    pub entry: Option<JitEntry>,
}

/// Compiled code of a function. It is called with the function's frame already built, exactly as
/// the interpreter would start on it, and returns the index of the instruction at which the
/// interpreter continues that frame: 0 if it did nothing, the index of a `Ret` once it has the
/// result, any instruction it will not execute itself; or that index with `JIT_THROW`: the
/// instruction raised (in a call compiled code made of the VM, a callee included), the exception
/// is pending, and the interpreter unwinds from there as if it had run the instruction itself.
/// Before it returns it stores to the frame every register that instruction and the ones after it
/// can read, with the frame's ownership rules (the value a store replaces is released). So
/// compiled code only ever fast-forwards the interpreter; it never returns from the frame or
/// unwinds it.
pub type JitEntry = unsafe extern "C" fn(base: *mut Value, vm: *mut Vm) -> u32;

/// The bit of `JitEntry`'s result that says its instruction raised.
pub const JIT_THROW: u32 = 1 << 31;

pub(crate) const CLOSURE_HEAD: usize = size_of::<Closure>();

/// The first captured cell of a closure.
#[inline(always)]
pub(crate) unsafe fn upvalues(c: *mut Closure) -> *mut Value {
    unsafe { (c as *mut Value).add(CLOSURE_HEAD / 8) }
}

/// A captured variable. A local that an inner function refers to lives here from its
/// declaration on; both functions reach it through the cell, so nothing has to happen when the
/// declaring frame returns.
#[repr(C)]
pub(crate) struct Cell {
    pub hdr: Header,
    pub value: Value,
}

/// A native function: a builtin written against the contract in `native.rs`. `hdr.a` = its
/// `length` (the arity of its table entry).
#[repr(C)]
pub(crate) struct Native {
    pub obj: Obj,
    /// The own properties, as a closure's.
    pub extra: *mut Value,
    pub f: NativeFn,
    /// Its `name`, the atom of its table entry's name.
    pub name: u32,
    /// Owned. A native with a prototype is a constructor: `new` accepts it, `F.prototype` reads
    /// it and `instanceof` looks for it. `UNDEFINED` for the others.
    pub prototype: Value,
    /// Null for a builtin. A host's function (`host.rs`): what `f`, the trampoline of every
    /// one, calls. Owned (a `Box`), released with the function.
    pub host: *mut crate::host::HostFn,
}

/// A plain object: `shape.inline_cap` values follow the struct; the rest are in `extra`.
///
/// `hdr.a` = 1: the realm made it from a builtin's table (a prototype, `Math`, `JSON`:
/// `Handle::is_builtin`). Which properties are enumerable is the shape's (`shape::HIDDEN`).
///
/// `hdr.b` = `HOST`: the object carries native data (a `Map`'s table, a generator's frame): one
/// more word after its inline slots points to it (`alloc_host`, `host_data`). Nothing else about
/// the object differs, so its properties are read, written and cached as any object's; the data
/// is dropped with the object (`free_one`).
#[repr(C)]
pub(crate) struct Object {
    pub obj: Obj,
    pub extra: *mut Value,
}

pub(crate) const OBJECT_HEAD: usize = size_of::<Object>();

/// `Object`'s `hdr.b`: native data follows the inline slots.
pub(crate) const HOST: u8 = 1;

/// What a host object carries: any Rust value that can show the values it holds (`Trace`, for
/// the cycle collector). What it owns is released by its `Drop` (a `Handle` field releases its
/// value; the VM's own kinds release by hand).
pub(crate) type HostData = Box<dyn Host>;

/// A host object's data as the VM sees it: the value itself, and its values for the collector.
pub(crate) trait Host: core::any::Any {
    fn as_any(&mut self) -> &mut dyn core::any::Any;
    fn values(&self, visit: &mut dyn FnMut(&crate::native::Handle));
}

impl<T: core::any::Any + crate::native::Trace> Host for T {
    fn as_any(&mut self) -> &mut dyn core::any::Any {
        self
    }
    fn values(&self, visit: &mut dyn FnMut(&crate::native::Handle)) {
        self.trace(visit)
    }
}

/// What a host object without data of its own holds once the collector has emptied it.
struct Emptied;
impl crate::native::Trace for Emptied {}

/// The values the data of a host object holds, each as many times as it holds a count of it.
pub(crate) unsafe fn host_values(o: *mut Object, visit: &mut dyn FnMut(&crate::native::Handle)) {
    unsafe { (**host_slot(o)).values(visit) }
}

/// Drops the data of a host object (what it holds is released), leaving the object with none:
/// the collector's way to take a dead object out of its cycles.
pub(crate) unsafe fn host_empty(o: *mut Object) {
    unsafe {
        let old = core::mem::replace(&mut **host_slot(o), Box::new(Emptied));
        drop(old);
    }
}

/// Where a host object keeps the pointer to its data: after its inline slots.
#[inline(always)]
unsafe fn host_slot(o: *mut Object) -> *mut *mut HostData {
    unsafe { inline_slots(o).add((*(*o).obj.shape).inline_cap as usize) as *mut *mut HostData }
}

/// A new object of the empty shape `shape` (a root) that carries `data`, counting its prototype
/// when the shape says so.
pub(crate) unsafe fn alloc_host(shape: *mut Shape, data: HostData) -> Value {
    unsafe {
        let cap = (*shape).inline_cap as usize;
        let o = rt::alloc_cell(OBJECT_HEAD + 8 * cap + 8) as *mut Object;
        o.write(Object { obj: Obj { hdr: Header { rc: 1, kind: KIND_OBJECT, a: 0, b: HOST, c: 0 }, shape }, extra: core::ptr::null_mut() });
        *host_slot(o) = Box::into_raw(Box::new(data));
        if (*shape).counted {
            incref(Value::object((*shape).proto as *const Header));
        }
        Value::object(o as *const Header)
    }
}

/// The native data of `v`, when it is a host object. The reference is to the data itself, which
/// lives as long as the object: the caller keeps the object alive and lets no other reference to
/// the data exist while it uses this one.
#[inline]
pub(crate) unsafe fn host_data<'a>(v: Value) -> Option<&'a mut dyn core::any::Any> {
    unsafe {
        if !v.is_object() {
            return None;
        }
        let h = v.ptr::<Header>();
        if (*h).kind != KIND_OBJECT || (*h).b & HOST == 0 {
            return None;
        }
        Some((**host_slot(h as *mut Object)).as_any())
    }
}

// The own properties of every kind that has them are at the same place.
const _: () = assert!(
    core::mem::offset_of!(Object, extra) == 16
        && core::mem::offset_of!(Closure, extra) == 16
        && core::mem::offset_of!(Native, extra) == 16
        && core::mem::offset_of!(Bound, extra) == 16
        && core::mem::offset_of!(Proxy, extra) == 16
        && core::mem::offset_of!(Array, extra) == 16
);

/// A function made by `bind`: calling it calls `target` with `this` and the bound arguments (they
/// follow the struct) before the call's own. Its `name` ("bound " and the target's) and `length`
/// are computed when it is made.
#[repr(C)]
pub(crate) struct Bound {
    pub obj: Obj,
    pub extra: *mut Value,
    /// Owned.
    pub target: Value,
    /// Owned.
    pub this: Value,
    /// The atom of its `name`.
    pub name: u32,
    pub nargs: u32,
    /// Its `length`: an integer from 0 up, or +inf (the target's length is any number).
    pub length: f64,
}

pub(crate) const BOUND_HEAD: usize = size_of::<Bound>();

/// The bound arguments.
#[inline(always)]
pub(crate) unsafe fn bound_args(b: *mut Bound) -> *mut Value {
    unsafe { (b as *mut Value).add(BOUND_HEAD / 8) }
}

/// The pair in the slot of an accessor property (`rt::ACCESSOR`): each half a function or
/// undefined, owned.
#[repr(C)]
pub(crate) struct Accessor {
    pub hdr: Header,
    pub get: Value,
    pub set: Value,
}

/// A new accessor pair (owned halves); a value tagged as a cell, so no generic path reads it.
pub(crate) fn new_accessor(get: Value, set: Value) -> Value {
    unsafe {
        let a = rt::alloc(size_of::<Accessor>()) as *mut Accessor;
        a.write(Accessor { hdr: Header { rc: 1, kind: KIND_ACCESSOR, a: 0, b: 0, c: 0 }, get, set });
        Value::cell(a as *const Header)
    }
}

/// An array: `len` elements in one block. An element that is not there (a hole: `new
/// Array(3)`, `delete a[1]`, a write past the end) is `Value::HOLE` in its place, and `holes`
/// counts them; whoever reads `elems` turns one into undefined, and the listing of indices
/// skips it. There is no sparse representation: a write far past the end fills the gap with
/// holes, up to `MAX_GAP` at once.
///
/// Its named properties (`index` and `input` on a match result) are in `extra`, right after
/// `Obj` as in a plain object: an array's shapes have no inline slots (`rt.array_shape` and its
/// children), so the generic property code and the overflow-slot caches read them as they read a
/// function's. `length` and the indices are never in the shape.
#[repr(C)]
pub(crate) struct Array {
    pub obj: Obj,
    /// The named properties (null until the first).
    pub extra: *mut Value,
    pub len: u32,
    pub cap: u32,
    pub elems: *mut Value,
    /// How many of the `len` elements are holes.
    pub holes: u32,
}

/// Whether `x` (an object) is an ordinary array without holes that is not closed: the test of the
/// element write fast path. An array's `hdr.a` is 0 for such an array (`HOLEY`, the closed bits and
/// a dense kind's), and the kind and that byte are read as one 16-bit value, so the test costs what
/// the test of the kind alone would. A dense array takes a path of its own (`dense.rs`).
#[inline(always)]
pub(crate) unsafe fn is_packed_array(h: *const Header) -> bool {
    const _: () = assert!(core::mem::offset_of!(Header, a) == core::mem::offset_of!(Header, kind) + 1);
    unsafe { (&raw const (*h).kind as *const u16).read_unaligned() == u16::from_ne_bytes([KIND_ARRAY, 0]) }
}

/// The bits of an array's `hdr.a`. Any of them takes the array off the write fast path
/// (`is_packed_array`); only `HOLEY` takes it off the read one (`is_holeless_array`).
pub(crate) const HOLEY: u8 = 1;
/// The array is not extensible: no element is added (past the end, or in a hole).
pub(crate) const NO_ADD: u8 = 2;
/// Its elements are not configurable: none is deleted, the length does not shrink (sealed).
pub(crate) const SEALED: u8 = 4;
/// Its elements and its `length` are not writable (frozen).
pub(crate) const READ_ONLY: u8 = 8;
/// A dense array of doubles (`f64[]`, `dense.rs`): every element a double, no hole, never closed.
pub(crate) const DENSE_F64: u8 = 16;
/// A dense array of int32s (`i32[]`): every element an int32, no hole, never closed.
pub(crate) const DENSE_I32: u8 = 32;
/// Either dense kind.
pub(crate) const DENSE: u8 = DENSE_F64 | DENSE_I32;

/// How an array is closed (`NO_ADD`, `SEALED`, `READ_ONLY`): 0 for an open one.
#[inline(always)]
pub(crate) unsafe fn array_closed(a: *const Array) -> u8 {
    unsafe { (*a).obj.hdr.a & (NO_ADD | SEALED | READ_ONLY) }
}

/// Closes an array so (`closing::close`). A dense array leaves its kind first: it is an ordinary
/// array from then on, its elements still numbers (`dense.rs`).
pub(crate) unsafe fn close_array(a: *mut Array, bits: u8) {
    unsafe { (*a).obj.hdr.a = ((*a).obj.hdr.a & !DENSE) | bits }
}

/// Whether `x` (an object) is an array without holes, closed or not, ordinary or dense: the test
/// of the element read fast path, one 16-bit compare under a mask.
#[inline(always)]
pub(crate) unsafe fn is_holeless_array(h: *const Header) -> bool {
    unsafe {
        (&raw const (*h).kind as *const u16).read_unaligned() & u16::from_ne_bytes([0xff, HOLEY]) == u16::from_ne_bytes([KIND_ARRAY, 0])
    }
}

/// Keeps an array's `hdr.a` saying whether it has holes.
#[inline(always)]
unsafe fn note_holes(a: *mut Array) {
    unsafe { (*a).obj.hdr.a = ((*a).obj.hdr.a & !HOLEY) | ((*a).holes != 0) as u8 }
}

/// The most holes one operation may add to an array (a write or a `length` far past the end):
/// 128 MB of elements. Past it the program ends (`unsupported`): JS engines switch such an
/// array to a table of its elements, which this one does not have.
pub(crate) const MAX_GAP: u32 = 1 << 24;

/// Element `i` of an array (borrowed): undefined for a hole and past the end.
#[inline(always)]
pub(crate) unsafe fn array_get(a: *const Array, i: u32) -> Value {
    unsafe {
        if i >= (*a).len {
            return Value::UNDEFINED;
        }
        let v = *(*a).elems.add(i as usize);
        if v == Value::HOLE { Value::UNDEFINED } else { v }
    }
}

/// Whether an array has element `i` (it is below the length and not a hole).
#[inline(always)]
pub(crate) unsafe fn array_has(a: *const Array, i: u32) -> bool {
    unsafe { i < (*a).len && *(*a).elems.add(i as usize) != Value::HOLE }
}

/// Makes the array `len` long (longer than it is): the new elements are holes.
pub(crate) unsafe fn array_extend(a: *mut Array, len: u32) {
    unsafe {
        let gap = len - (*a).len;
        if gap > MAX_GAP {
            crate::error::unsupported("a sparse array (more than 16 million holes added at once)");
        }
        for _ in 0..gap {
            array_push(a, Value::HOLE);
        }
        (*a).holes += gap;
        note_holes(a);
    }
}

/// `a[n] = v` (`v` owned): an element replaced, a hole filled, the next element appended, or
/// the array extended with holes up to `n`.
pub(crate) unsafe fn array_set(a: *mut Array, n: u32, v: Value) {
    unsafe {
        if n >= (*a).len {
            if n > (*a).len {
                array_extend(a, n);
            }
            return array_push(a, v);
        }
        let p = (*a).elems.add(n as usize);
        let old = core::mem::replace(&mut *p, v);
        if old == Value::HOLE {
            (*a).holes -= 1;
            note_holes(a);
        } else {
            decref_if_heap(old);
        }
    }
}

/// `delete a[i]`: the element becomes a hole.
pub(crate) unsafe fn array_delete(a: *mut Array, i: u32) {
    unsafe {
        if !array_has(a, i) {
            return;
        }
        let old = core::mem::replace(&mut *(*a).elems.add(i as usize), Value::HOLE);
        (*a).holes += 1;
        note_holes(a);
        decref_if_heap(old);
    }
}

/// Removes the last element (the array is not empty) and returns it (owned; undefined for a
/// hole).
pub(crate) unsafe fn array_pop(a: *mut Array) -> Value {
    unsafe {
        (*a).len -= 1;
        // The slot leaves the array with its reference.
        let v = *(*a).elems.add((*a).len as usize);
        if v == Value::HOLE {
            (*a).holes -= 1;
            note_holes(a);
            return Value::UNDEFINED;
        }
        v
    }
}

/// The first inline slot of an object.
#[inline(always)]
pub(crate) unsafe fn inline_slots(o: *mut Object) -> *mut Value {
    unsafe { (o as *mut Value).add(OBJECT_HEAD / 8) }
}

/// Where `o[atom]` is, for the uncached paths: the holder (`o` itself or a prototype) and the
/// slot, which may hold an accessor pair (`Shape::is_accessor`). Plain objects, functions and
/// arrays (their named ones) have own properties. The interpreter's cached lookup (`get_prop_slow`)
/// walks the same way with its own copy, because it caches as it goes: sharing this function cost
/// the no-ic N-body 9%.
#[inline(always)]
pub(crate) unsafe fn lookup(o: *mut Obj, atom: u32) -> Option<(*mut Obj, usize)> {
    unsafe {
        let mut holder = o;
        while !holder.is_null() {
            let hs = (*holder).shape;
            if let Some(slot) = (*hs).find(atom) {
                return Some((holder, slot));
            }
            holder = (*hs).proto;
        }
        None
    }
}

/// The value in a slot of a plain object or a function (borrowed): an accessor pair when the slot
/// is an accessor's.
#[inline(always)]
pub(crate) unsafe fn slot_value(holder: *mut Obj, slot: usize) -> Value {
    unsafe {
        let cap = (*(*holder).shape).inline_cap as usize;
        if slot < cap { *inline_slots(holder as *mut Object).add(slot) } else { *(*(holder as *mut Object)).extra.add(slot - cap) }
    }
}

/// Whether `p` is on the prototype chain of `o` (`instanceof`, and what makes an object an
/// error for ToString).
pub(crate) unsafe fn inherits(o: *mut Obj, p: *mut Obj) -> bool {
    unsafe {
        let mut q = (*(*o).shape).proto;
        while !q.is_null() {
            if q == p {
                return true;
            }
            q = (*(*q).shape).proto;
        }
        false
    }
}

/// Capacity of the overflow array for `n` overflow properties.
pub(crate) fn extra_cap(n: usize) -> usize {
    n.next_power_of_two().max(4)
}

#[inline(always)]
pub(crate) unsafe fn incref(v: Value) {
    unsafe { (*v.ptr::<Header>()).rc += 1 }
}

#[inline(always)]
pub(crate) unsafe fn incref_if_heap(v: Value) {
    if v.is_heap() {
        unsafe { incref(v) }
    }
}

/// Gives back one count of a heap value: the cell is freed when it was the last.
///
/// # Safety
///
/// `v` is a heap value (`is_heap`) whose cell is alive, and the caller owns the count it gives
/// back: it does not use `v` afterwards unless it holds another count.
#[inline(always)]
pub unsafe fn decref(v: Value) {
    unsafe {
        let h = v.ptr::<Header>();
        let rc = (*h).rc - 1;
        (*h).rc = rc;
        if rc == 0 {
            free_object(h);
        }
    }
}

#[inline(always)]
pub(crate) unsafe fn decref_if_heap(v: Value) {
    if v.is_heap() {
        unsafe { decref(v) }
    }
}

/// Objects whose count reached zero while another one was being freed.
static mut FREE_QUEUE: Vec<*mut Header> = Vec::new();
static mut FREEING: bool = false;

/// Whether a cell is being freed right now (a finalizer or a data's drop is running): no
/// collection then.
pub(crate) fn freeing() -> bool {
    unsafe { FREEING }
}

/// Frees an object and, through a queue, everything that dies with it: releasing a child from
/// inside its parent's release would recurse once per link of a chain, on the native stack.
///
/// `free_one` re-enters this function (a child's count reaches zero), so no reference to the
/// queue is held across it: each access borrows the static for that one operation.
#[inline(never)]
pub(crate) unsafe fn free_object(h: *mut Header) {
    unsafe {
        if FREEING {
            (*(&raw mut FREE_QUEUE)).push(h);
            return;
        }
        FREEING = true;
        free_one(h);
        loop {
            let next = (*(&raw mut FREE_QUEUE)).pop();
            match next {
                Some(next) => free_one(next),
                None => break,
            }
        }
        FREEING = false;
    }
}

/// Releases what the overflow array of an object or a function holds (`n - cap` properties) and
/// the array, and the count on a prototype that the shape's objects hold (`Shape::counted`).
unsafe fn release_extra(o: *mut Object, shape: &Shape, n: usize, cap: usize) {
    unsafe {
        if n > cap {
            for j in 0..n - cap {
                decref_if_heap(*(*o).extra.add(j));
            }
            dealloc((*o).extra as *mut u8, Layout::array::<Value>(extra_cap(n - cap)).unwrap());
        }
        if shape.counted {
            decref(Value::object(shape.proto as *const Header));
        }
    }
}

unsafe fn free_one(h: *mut Header) {
    unsafe {
        // The weak references to it, if it has any, are emptied first (`weak.rs`).
        if crate::weak::watched(h) {
            crate::weak::on_free(h);
        }
        match (*h).kind {
            KIND_OBJECT => {
                let o = h as *mut Object;
                let shape = &*(*o).obj.shape;
                let n = shape.keys.len();
                let cap = shape.inline_cap as usize;
                let slots = inline_slots(o);
                for j in 0..n.min(cap) {
                    decref_if_heap(*slots.add(j));
                }
                if n > cap || shape.counted {
                    release_extra(o, shape, n, cap);
                }
                // The data's own drop releases what it holds; a cell freed by that waits in the
                // queue (`free_object`).
                let host = (*h).b & HOST != 0;
                if host {
                    drop(Box::from_raw(*host_slot(o)));
                }
                if shape.dict {
                    Shape::free_dict((*o).obj.shape as *mut Shape);
                }
                rt::free_cell(h as *mut u8, OBJECT_HEAD + 8 * cap + 8 * host as usize);
            }
            KIND_ARRAY => {
                let a = h as *mut Array;
                for j in 0..(*a).len as usize {
                    decref_if_heap(*(*a).elems.add(j));
                }
                if (*a).cap > 0 {
                    dealloc((*a).elems as *mut u8, Layout::array::<Value>((*a).cap as usize).unwrap());
                }
                // Named properties move it off the array shape (and only they do).
                if (*a).obj.shape != (*rt::rt()).array_shape as *const Shape {
                    release_function_props(h);
                }
                rt::free(h as *mut u8, size_of::<Array>());
            }
            KIND_CLOSURE => {
                release_function_props(h);
                let n = (*h).c as usize;
                let up = upvalues(h as *mut Closure);
                for j in 0..n {
                    decref(*up.add(j));
                }
                rt::free_cell(h as *mut u8, CLOSURE_HEAD + 8 * n);
            }
            KIND_CELL => {
                decref_if_heap((*(h as *mut Cell)).value);
                rt::free(h as *mut u8, size_of::<Cell>());
            }
            KIND_NATIVE => {
                release_function_props(h);
                decref_if_heap((*(h as *mut Native)).prototype);
                let host = (*(h as *mut Native)).host;
                if !host.is_null() {
                    drop(Box::from_raw(host));
                }
                rt::free(h as *mut u8, size_of::<Native>());
            }
            KIND_BOUND => {
                release_function_props(h);
                let b = h as *mut Bound;
                decref_if_heap((*b).target);
                decref_if_heap((*b).this);
                let n = (*b).nargs as usize;
                for j in 0..n {
                    decref_if_heap(*bound_args(b).add(j));
                }
                rt::free_cell(h as *mut u8, BOUND_HEAD + 8 * n);
            }
            crate::typedarray::KIND_TYPED => crate::typedarray::free(h),
            KIND_PROXY => {
                // A private field (`interp/private.rs`) is the only property a proxy has: it
                // moves the proxy off the shape all proxies start with.
                if (*h.cast::<Obj>()).shape != (*rt::rt()).proxy_shape as *const Shape {
                    release_function_props(h);
                }
                let p = h as *mut Proxy;
                decref_if_heap((*p).target);
                decref_if_heap((*p).handler);
                rt::free(h as *mut u8, size_of::<Proxy>());
            }
            KIND_ACCESSOR => {
                let a = h as *mut Accessor;
                decref_if_heap((*a).get);
                decref_if_heap((*a).set);
                rt::free(h as *mut u8, size_of::<Accessor>());
            }
            KIND_STRING => crate::string::free(h),
            _ => core::hint::unreachable_unchecked(),
        }
    }
}

/// The own properties of a function of any kind, an array or a typed array (all in its overflow
/// array), and the count on its prototype its shape may hold.
pub(crate) unsafe fn release_function_props(h: *mut Header) {
    unsafe {
        let o = h as *mut Object;
        let shape = &*(*o).obj.shape;
        let n = shape.keys.len();
        if n > 0 || shape.counted {
            release_extra(o, shape, n, 0);
        }
        if shape.dict {
            Shape::free_dict((*o).obj.shape as *mut Shape);
        }
    }
}

/// Appends an owned value.
#[inline(always)]
pub(crate) unsafe fn array_push(a: *mut Array, v: Value) {
    unsafe {
        if (*a).len == (*a).cap {
            array_grow(a);
        }
        *(*a).elems.add((*a).len as usize) = v;
        (*a).len += 1;
    }
}

/// An array is shorter than `MAX_LENGTH` (2^31 - 2^16 elements, 16 GB of values): one grown past
/// it ends the program, as one past the memory would (the compiler's counter proof relies on the
/// limit). The capacity (a u32) can always grow by one more element below it.
#[inline(never)]
unsafe fn array_grow(a: *mut Array) {
    unsafe {
        let old = (*a).cap as usize;
        let limit = crate::MAX_LENGTH as usize - 1;
        if old >= limit {
            crate::error::unsupported("an array of 2^31 - 2^16 elements or more");
        }
        let new = (old * 2).clamp(4, limit);
        let layout = values_layout(new);
        (*a).elems = checked(if old == 0 {
            alloc(layout) as *mut Value
        } else {
            realloc((*a).elems as *mut u8, values_layout(old), layout.size()) as *mut Value
        });
        (*a).cap = new as u32;
    }
}

/// A new array that takes ownership of `n` values (`n` below 2^32 - 1: the callers check JS's
/// limit first).
pub(crate) unsafe fn new_array(src: *const Value, n: usize) -> *mut Array {
    unsafe {
        if n >= u32::MAX as usize {
            crate::vm::fatal("internal error: an array made past its length limit");
        }
        let a = rt::alloc(size_of::<Array>()) as *mut Array;
        let elems = if n > 0 { checked(alloc(values_layout(n)) as *mut Value) } else { core::ptr::null_mut() };
        core::ptr::copy_nonoverlapping(src, elems, n);
        a.write(Array {
            obj: Obj { hdr: Header { rc: 1, kind: KIND_ARRAY, a: 0, b: 0, c: 0 }, shape: (*rt::rt()).array_shape },
            extra: core::ptr::null_mut(),
            len: n as u32,
            cap: n as u32,
            elems,
            holes: 0,
        });
        a
    }
}
