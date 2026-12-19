//! `Cx`: what a native function may ask of the VM.
//!
//! Every method here is a thin door to the VM's own implementation of the operation: the
//! conversions are `string::convert`'s, the property reads and writes the interpreter's slow
//! paths, a call is the interpreter run on a pseudo-frame (`Vm::call_at`). The fast case of a
//! hot method (a number for `to_number`, an array for `get_index` / `push`) is inlined into the
//! builtin; the rest is out of line.

use super::{Class, Handle, Key, KeyRef, Name, Throw};
use crate::error::{INVALID_STRING_LENGTH, Kind, STACK_OVERFLOW, new_error};
use crate::func;
use crate::interp;
use crate::js::Js;
use crate::number::{to_int32, to_integer_or_infinity, to_length};
use crate::object::{array_push, incref_if_heap, new_array};
use crate::realm;
use crate::rt::{self, ATOM_LENGTH, intern};
use crate::string::{self, ConvError, MAX_LEN, StrBuf, convert};
use crate::value::Value;
use crate::vm::{Vm, new_object};

/// The largest length of an array-like (2^53 - 1), the bound of ToLength.
const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;

/// The prototype the realm made for `class` (borrowed), for an instance about to be made. When
/// the class's table has a `[Symbol.toPrimitive]` (`Date`), ToPrimitive must look for one from
/// now on (`Runtime::hooks`). Panics when the realm did not register `class` (a builtin's bug).
fn class_entry(class: &'static Class) -> Value {
    let (proto, converts) = realm::class_entry(class).unwrap_or_else(|| panic!("class {} is not in the realm", class.name));
    if converts {
        rt::note_symbol_key(rt::SYM_TO_PRIMITIVE);
    }
    proto
}

/// The VM, seen through the contract: a builtin gets `&mut Cx`, which is the VM itself
/// (`repr(transparent)`) with only these methods. Being the VM pointer and nothing more, it costs
/// the call nothing to pass: what describes the call (where its arguments end, whether `new`
/// made it) is in the VM's `native` record, which `call_native` fills and `call` restores after a
/// nested run.
#[repr(transparent)]
pub struct Cx(Vm);

impl Cx {
    /// The VM as a `Cx`, for the native call the VM's `native` record describes.
    #[inline(always)]
    pub(crate) unsafe fn of<'a>(vm: *mut Vm) -> &'a mut Cx {
        unsafe { &mut *(vm as *mut Cx) }
    }

    /// Whether the function was called by `new`.
    pub fn is_construct(&self) -> bool {
        self.0.native.new_target != Value::UNDEFINED
    }

    /// NewTarget: the constructor `new` named (a subclass's, or the function itself), undefined
    /// in a plain call. An abstract class's constructor compares it with itself (`Iterator`).
    pub fn new_target(&self) -> Handle {
        let nt = self.0.native.new_target;
        unsafe { incref_if_heap(nt) };
        Handle::from_raw(nt)
    }

    #[inline(always)]
    pub(super) fn vm(&mut self) -> *mut Vm {
        &raw mut self.0
    }

    /// Where an operation of this call runs JS (a getter, a conversion's method): above the
    /// call's arguments.
    #[inline(always)]
    pub(super) fn js(&mut self) -> Js {
        unsafe { Js::native(self.vm()) }
    }

    /// The result of a VM function that returns an owned value or `EXCEPTION`.
    #[inline(always)]
    pub(super) fn result(v: Value) -> Result<Handle, Throw> {
        if v == Value::EXCEPTION { Err(Throw::pending()) } else { Ok(Handle::from_raw(v)) }
    }

    // -----------------------------------------------------------------------------------------
    // Making values that live on the heap

    /// A new instance of `class` (as `new_instance`) that carries `data`: what a builtin whose
    /// objects have state of their own makes (`Map`). The data is dropped with the object, and
    /// what it owns with it (a `Handle` field releases its value).
    pub fn new_instance_with<T: core::any::Any + super::Trace>(&mut self, class: &'static Class, data: T) -> Handle {
        let o = self.new_instance_with_data(class, Box::new(data));
        // A map's or a set's data says so in the header, for the interpreter (`collection`).
        unsafe { crate::object::mark_host(o.raw(), super::collection::tag_of::<T>()) };
        o
    }

    pub(crate) fn new_instance_with_data(&mut self, class: &'static Class, data: crate::object::HostData) -> Handle {
        let own = class_entry(class);
        let nt = unsafe { (*self.vm()).native.new_target };
        Handle::from_raw(unsafe { crate::func::host_instance(own, nt, data) })
    }

    /// A new object that carries `data` (as `new_instance_with`), with no properties, whose
    /// prototype is the realm's `intrinsic`: an object of a prototype no constructor has (a
    /// `Map`'s iterator). Panics when the realm has no such prototype.
    pub fn new_object_with<T: core::any::Any + super::Trace>(&mut self, intrinsic: super::Intrinsic, data: T) -> Handle {
        let shape = realm::intrinsic_root(intrinsic).unwrap_or_else(|| panic!("the realm has no {intrinsic:?}"));
        // A Symbol wrapper converts through Symbol.prototype's `[Symbol.toPrimitive]`: from now
        // on ToPrimitive looks for one (`Runtime::hooks`), as for a date.
        if intrinsic == super::Intrinsic::SymbolPrototype {
            rt::note_symbol_key(rt::SYM_TO_PRIMITIVE);
        }
        unsafe {
            let o = crate::object::alloc_host(shape, Box::new(data));
            crate::object::mark_host(o, super::collection::tag_of::<T>());
            Handle::from_raw(o)
        }
    }

    /// A new object that carries `data` (as `new_instance_with`), with no properties, whose
    /// prototype is `proto` (an object: an async generator function's `prototype`), counted when
    /// it is not one of the realm's. Panics when `proto` is no object.
    pub fn new_object_with_prototype<T: core::any::Any + super::Trace>(&mut self, proto: &Handle, data: T) -> Handle {
        assert!(proto.is_object(), "new_object_with_prototype of a value that is no object");
        let p = proto.raw().ptr::<crate::object::Obj>();
        let shape = if realm::is_prototype(p) { rt::root_shape(p, 1) } else { rt::root(p, 1, rt::RootKind::Object, true) };
        unsafe {
            let o = crate::object::alloc_host(shape, Box::new(data));
            crate::object::mark_host(o, super::collection::tag_of::<T>());
            Handle::from_raw(o)
        }
    }

    /// Runs `f` on the data of `o`, when `o` is an object made by `new_instance_with` with data
    /// of type `T`. `f` cannot reach the VM (it gets no `Cx`), so nothing else can touch the data
    /// while it runs; a `Handle` it drops is released.
    pub fn with_data<T: core::any::Any, R>(&mut self, o: &Handle, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        let data = unsafe { crate::object::host_data(o.raw()) }?;
        data.downcast_mut::<T>().map(f)
    }

    /// Continues the generator `generator` with `v` as `next` (`ResumeMode::Next`), `throw` or
    /// `return` does: the value it yielded, awaits or returned, and which of these it did
    /// (`GenStep`). `None`: `generator` is not a generator object.
    pub fn resume_generator(&mut self, generator: &Handle, mode: super::ResumeMode, v: &Handle) -> Option<Result<(Handle, super::GenStep), Throw>> {
        let js = self.js();
        let r = unsafe { crate::interp::resume_generator(js, generator.raw(), mode, v.raw()) }?;
        Some(match r {
            Ok((value, done)) => Ok((Handle::from_raw(value), done)),
            Err(()) => Err(Throw::pending()),
        })
    }

    /// A new ArrayBuffer of `len` zero bytes (at most `MAX_BYTES`), an instance of `class`
    /// itself whatever is being constructed (a typed array's constructor makes its buffer with
    /// this: the new target is the typed array's, not the buffer's). V8's RangeError ("Array
    /// buffer allocation failed") when the system refuses the bytes.
    pub fn array_buffer(&mut self, class: &'static Class, len: usize) -> Result<Handle, Throw> {
        let Some(buffer) = crate::typedarray::buffer(len) else { return Err(self.range_error(crate::typedarray::ALLOCATION_FAILED)) };
        let own = self.class_prototype(class);
        Ok(Handle::from_raw(unsafe { crate::func::host_instance(own.raw(), Value::UNDEFINED, Box::new(buffer)) }))
    }

    /// The length in bytes of `buffer`, when it is an ArrayBuffer.
    pub fn array_buffer_len(&mut self, buffer: &Handle) -> Option<usize> {
        unsafe { crate::typedarray::buffer_len(buffer.raw()) }
    }

    /// A typed array of `len` elements of `elem` over `buffer` from byte `offset`, with the
    /// prototype of `class` (the realm's class of `elem`). `None` when `buffer` is no ArrayBuffer,
    /// `offset` is not a multiple of the element size, or the view does not fit the buffer.
    pub fn typed_array(&mut self, class: &'static Class, elem: super::Elem, buffer: &Handle, offset: usize, len: usize) -> Option<Handle> {
        let shape = crate::realm::typed_shape(class, elem);
        unsafe { crate::typedarray::new(shape, elem, buffer.raw(), offset, len) }.map(Handle::from_raw)
    }

    /// A new typed array of `len` zero elements of `elem` (at most `MAX_BYTES` bytes of them), an
    /// instance of `class` (the realm's class of `elem`) whose bytes are its own: in its cell when
    /// they fit, its buffer made when the program asks for it (`typedarray.rs`); else over a new
    /// ArrayBuffer of the realm's. V8's RangeError ("Array buffer allocation failed") when the
    /// system refuses the bytes, or when they would be more than `MAX_BYTES`.
    pub fn new_typed_array(&mut self, class: &'static Class, elem: super::Elem, len: usize) -> Result<Handle, Throw> {
        let shape = crate::realm::typed_shape(class, elem);
        match unsafe { crate::typedarray::fresh(shape, elem, len) } {
            Some(t) => Ok(Handle::from_raw(t)),
            None => Err(self.range_error(crate::typedarray::ALLOCATION_FAILED)),
        }
    }

    /// The element type and the length of `v`, when it is a typed array.
    pub fn typed_array_info(&mut self, v: &Handle) -> Option<(super::Elem, usize)> {
        unsafe { crate::typedarray::info(v.raw()) }
    }

    /// A new typed array of `elem` (an instance of `class`, the realm's class of `elem`) holding the
    /// elements of `source` converted, when they can be read at once: an array without holes or a
    /// typed array whose every element is of `elem`'s content type (`typedarray::storable`: a
    /// number, or a BigInt for a `BigInt64Array` / `BigUint64Array`), at most `MAX_BYTES` of them,
    /// and, when the caller would iterate it (`iterated`: `from`, the constructor given an array),
    /// one whose iteration runs no code (`realm::plain_iteration`). One pass, one conversion loop
    /// per element type (`typedarray::store_source`), what converting the values one by one gives
    /// to the bit. `None` otherwise, with nothing made: the caller takes the iterator protocol (or
    /// raises the content type's TypeError for a typed array of the other).
    pub fn typed_array_from(&mut self, class: &'static Class, elem: super::Elem, source: &Handle, iterated: bool) -> Option<Handle> {
        let shape = crate::realm::typed_shape(class, elem);
        unsafe { crate::typedarray::from_numbers(shape, elem, source.raw(), iterated) }.map(Handle::from_raw)
    }

    /// A new array of the elements of the typed array `source`, when iterating it runs no code
    /// (`realm::plain_iteration`): what `Array.from` makes of it, at once, each element as reading
    /// it gives it. `None` otherwise: the caller iterates it.
    pub fn array_of_typed(&mut self, source: &Handle) -> Option<Handle> {
        unsafe { crate::typedarray::to_array(source.raw()) }.map(Handle::from_raw)
    }

    /// `t.set(source)` from element `offset`, the source's length fitting there: the elements of
    /// an array without holes or of a typed array, converted at once (a source whose bytes overlap
    /// `t`'s read before any is written), what writing the values one by one gives to the bit.
    /// `false`, with nothing done, when `t` is no typed array, the source is neither, or its
    /// elements are not all of `t`'s content type (`typedarray::storable`: numbers, or BigInts for
    /// a `BigInt64Array` / `BigUint64Array`): the caller reads it as an array-like, or raises.
    pub fn set_from(&mut self, t: &Handle, offset: usize, source: &Handle) -> bool {
        unsafe {
            let Some(ta) = crate::typedarray::as_typed(t.raw()) else { return false };
            let Some(src) = crate::typedarray::source_of(source.raw()) else { return false };
            let len = (*ta).len as usize;
            if offset > len || src.len() > len - offset || !crate::typedarray::storable(crate::typedarray::elem_of(ta), src) {
                return false;
            }
            crate::typedarray::store_source(ta, offset, src)
        }
    }

    /// Writes `values` to the typed array `t` from element `offset` on, each converted as its
    /// element type converts: the bulk path of `set`, `from` and `of` when every value is a number
    /// (no conversion can run code), or for a `BigInt64Array` / `BigUint64Array` a BigInt (its low
    /// 64 bits). `false`, with nothing written, when `t` is no typed array, the values do not fit
    /// from `offset`, or one of them is not of that kind: the caller then writes them one by one.
    pub fn store_numbers(&mut self, t: &Handle, offset: usize, values: &[Handle]) -> bool {
        unsafe {
            let Some(ta) = crate::typedarray::as_typed(t.raw()) else { return false };
            let len = (*ta).len as usize;
            if offset > len || values.len() > len - offset {
                return false;
            }
            if crate::typedarray::elem_of(ta).is_bigint() {
                if values.iter().any(|v| !v.raw().is_bigint()) {
                    return false;
                }
                for (i, v) in values.iter().enumerate() {
                    crate::typedarray::store_word(ta, offset + i, crate::bigint::low_word(v.raw()));
                }
                return true;
            }
            if values.iter().any(|v| v.raw().to_f64().is_none()) {
                return false;
            }
            for (i, v) in values.iter().enumerate() {
                crate::typedarray::store_f64(ta, offset + i, v.raw().to_f64().unwrap());
            }
            true
        }
    }

    /// The elements of the typed array `t` in order, each as reading it gives it (a number, or a
    /// BigInt for a `BigInt64Array` / `BigUint64Array`), at once: what a method that reads every
    /// element before anything else (`sort`, `toSorted`) reads. `None` when `t` is no typed array.
    pub fn typed_elements(&mut self, t: &Handle) -> Option<Vec<Handle>> {
        unsafe {
            let ta = crate::typedarray::as_typed(t.raw())?;
            Some((0..(*ta).len as usize).map(|i| Handle::from_raw(crate::typedarray::load_value(ta, i))).collect())
        }
    }

    /// Sorts the typed array `t` in place in the order of `sort` without a comparator (numeric, -0
    /// before +0, NaN last; for the BigInts' types by value), at once (`typedarray::sort_default`):
    /// no code runs. `false`, with nothing done, when `t` is no typed array.
    pub fn sort_typed(&mut self, t: &Handle) -> bool {
        unsafe {
            let Some(ta) = crate::typedarray::as_typed(t.raw()) else { return false };
            crate::typedarray::sort_default(ta);
            true
        }
    }

    /// The numbers of the array `a`, when it is an array without holes whose every element is a
    /// number: what `set` and `from` read of a dense array (or of any array of numbers) at once.
    pub fn array_numbers(&mut self, a: &Handle) -> Option<Vec<Handle>> {
        let arr = a.array()?;
        unsafe {
            let n = (*arr).len as usize;
            let mut out = Vec::with_capacity(n);
            for i in 0..n {
                let v = *(*arr).elems.add(i);
                v.to_f64()?;
                out.push(Handle::from_raw(v));
            }
            Some(out)
        }
    }

    /// The elements `from..to` of `a` as a new ordinary array, when `a` is an array without holes
    /// that has them all: each is its own data property, so reading it asks no getter and no
    /// prototype, and the copy is what reading them one by one makes (`slice`'s fast path; a dense
    /// array's copy is an ordinary array of its numbers). `None` when it is no such array.
    pub fn slice_holeless(&mut self, a: &Handle, from: u64, to: u64) -> Option<Handle> {
        let arr = a.array()?;
        unsafe {
            if !crate::object::is_holeless_array(arr as *const crate::object::Header) || to > (*arr).len as u64 || from > to {
                return None;
            }
            let src = (*arr).elems.add(from as usize);
            let n = (to - from) as usize;
            for j in 0..n {
                crate::object::incref_if_heap(*src.add(j));
            }
            Some(Handle::from_raw(Value::object(new_array(src, n) as *const _)))
        }
    }

    /// Tells the host about a promise's rejection (HostPromiseRejectionTracker): `handled`
    /// false when `promise` was rejected with `reason` while nothing handles it, true when a
    /// handler is added to such a promise later. Nothing when the host does not listen.
    pub fn promise_rejection(&mut self, promise: &Handle, reason: &Handle, handled: bool) {
        if let Some((hook, data)) = self.0.rejection {
            unsafe { hook(data, promise.raw().0, reason.raw().0, handled) };
        }
    }

    /// Frees the objects that only keep each other alive (`gc.rs`): how many cells that can hold
    /// references there were, and how many of them were freed.
    pub fn collect(&mut self) -> (usize, usize) {
        let c = self.0.collect();
        (c.cells, c.freed)
    }

    /// A weak reference to `target`: it does not keep it alive, and `deref` gives it back
    /// while something else does. `None` when `target` is not an object.
    pub fn weak(&mut self, target: &Handle) -> Option<super::Weak> {
        target.is_object().then(|| unsafe { super::Weak::new(target.raw()) })
    }

    /// What a weak reference points to, while it is alive.
    pub fn deref(&mut self, weak: &super::Weak) -> Option<Handle> {
        weak.target().map(Handle::from_raw)
    }

    /// `new Proxy(target, handler)`; `None` unless both are objects.
    pub fn proxy(&mut self, target: &Handle, handler: &Handle) -> Option<Handle> {
        (target.is_object() && handler.is_object()).then(|| Handle::from_raw(unsafe { crate::proxy::new(target.raw(), handler.raw()) }))
    }

    /// Revokes the proxy `p` (what `Proxy.revocable`'s function does): every trap of it is a
    /// TypeError from now on. Whether `p` is a proxy.
    pub fn revoke_proxy(&mut self, p: &Handle) -> bool {
        unsafe { crate::proxy::revoke(p.raw()) }
    }

    /// The context whose code runs now: a number to give [`enqueue_job_in`](Cx::enqueue_job_in)
    /// later.
    pub fn current_context(&mut self) -> u32 {
        unsafe { (*self.vm()).current }
    }

    /// Adds a job: `f` is called with `args` (and `this` undefined) after the host's current
    /// call into the VM is over and the jobs added before it have run (`Vm::run_jobs`). It runs
    /// in the context current now, the one of the code that queues it (dropped if the host frees
    /// that context first: `Vm::run_job`).
    pub fn enqueue_job(&mut self, f: super::NativeFn, args: Vec<Handle>) {
        let context = self.current_context();
        self.enqueue_job_in(context, f, args);
    }

    /// [`enqueue_job`](Cx::enqueue_job) in `context`: the job runs there, and not at all once
    /// the host has freed it. What a promise's reaction is: its job belongs to the code that
    /// reacted, not to whatever code settled the promise (a host settling a swapped-out
    /// context's promise from the live one runs none of the old context's code).
    pub fn enqueue_job_in(&mut self, context: u32, f: super::NativeFn, args: Vec<Handle>) {
        let args = args.into_iter().map(Handle::into_raw).collect();
        unsafe { (*self.vm()).jobs.push_back((f, args, context)) };
    }

    /// A new native function object (not a constructor) for `f`, named `name`.
    pub fn function(&mut self, name: &'static str, f: super::NativeFn, length: u8) -> Handle {
        Handle::from_raw(crate::vm::new_native(name, f, length))
    }

    /// A function (not a constructor) for `f` that carries `values`: a call of it is `f` with
    /// them before its own arguments (`args.get(0)` is the first value), and `this` undefined.
    /// Its `name` and `length` are these, as the spec's built-in functions made at run time
    /// have them (a promise's resolving functions: anonymous, of length 1). It is a bound
    /// function of the native underneath.
    pub fn function_with(&mut self, name: &'static str, f: super::NativeFn, length: u8, values: &[Handle]) -> Handle {
        let native = Handle::from_raw(crate::vm::new_native(name, f, length));
        let raw = unsafe { core::slice::from_raw_parts(values.as_ptr() as *const Value, values.len()) };
        Handle::from_raw(unsafe { func::bound(native.raw(), Value::UNDEFINED, raw, intern(name), length as f64) })
    }

    /// A new symbol, with the description `description` (a string) or none. It is never freed:
    /// past 2^31 - 1 symbols, a RangeError.
    pub fn symbol(&mut self, description: Option<&Handle>) -> Result<Handle, Throw> {
        let units: Option<Vec<u16>> = description.and_then(|d| d.as_units()).map(|u| match u {
            crate::string::Units::Narrow(b) => b.iter().map(|x| *x as u16).collect(),
            crate::string::Units::Wide(w) => w.to_vec(),
        });
        match crate::rt::new_symbol(units.as_deref()) {
            Some(key) => Ok(Handle::from_raw(Value::symbol(key))),
            None => Err(self.symbols_full()),
        }
    }

    /// The RangeError of a symbol table with no room left (`rt::add_symbol`).
    #[cold]
    pub(super) fn symbols_full(&mut self) -> Throw {
        unsafe { rt::throw_symbols_full(self.vm()) };
        Throw::pending()
    }

    /// A symbol's description (a string), or undefined when it has none or `sym` is no symbol.
    pub fn symbol_description(&mut self, sym: &Handle) -> Handle {
        let d = if sym.is_symbol() { crate::rt::symbol_description(sym.raw().symbol_key()) } else { None };
        match d {
            Some(d) => Handle::from_raw(crate::build::string(&d)),
            None => Handle::undefined(),
        }
    }

    /// SymbolDescriptiveString: `Symbol(description)`, what `String(sym)` gives (lone surrogates
    /// kept). Panics when `sym` is no symbol.
    pub fn symbol_string(&mut self, sym: &Handle) -> Handle {
        assert!(sym.is_symbol(), "symbol_string of a value that is no symbol");
        let mut u: Vec<u16> = "Symbol(".encode_utf16().collect();
        u.extend(crate::rt::symbol_description(sym.raw().symbol_key()).unwrap_or_default());
        u.push(b')' as u16);
        Handle::from_raw(crate::build::string(&u))
    }

    /// `Symbol.for(key)`: the registry's symbol for the string `key`, made with `key` as its
    /// description the first time (a RangeError past 2^31 - 1 symbols). Panics when `key` is no
    /// string (ToString is the builtin's step).
    pub fn symbol_for(&mut self, key: &Handle) -> Result<Handle, Throw> {
        let u = key.as_units().expect("Symbol.for of a string");
        let units: Vec<u16> = (0..u.len()).map(|i| u.at(i)).collect();
        let atom = unsafe { string::atom_of(key.raw().ptr()) };
        match rt::symbol_for(atom, &units) {
            Some(key) => Ok(Handle::from_raw(Value::symbol(key))),
            None => Err(self.symbols_full()),
        }
    }

    /// `Symbol.keyFor(sym)`: the string the registry has `sym` under, undefined when it is not
    /// the registry's (or no symbol).
    pub fn symbol_key_for(&mut self, sym: &Handle) -> Handle {
        if !sym.is_symbol() {
            return Handle::undefined();
        }
        match rt::symbol_key_for(sym.raw().symbol_key()) {
            Some(atom) => Handle::from_raw(rt::atom_string(atom)),
            None => Handle::undefined(),
        }
    }

    /// A value as V8 names it in "... is not a function" and "... is not iterable", without
    /// running JS: "number 5", "string \"abc\"", "object null", "undefined", "object",
    /// "function", "symbol".
    pub fn describe(&mut self, v: &Handle) -> String {
        crate::error::describe_typed(v.raw())
    }

    /// A string with this text. A RangeError past the string length limit.
    pub fn string(&mut self, s: &str) -> Result<Handle, Throw> {
        // A UTF-8 text has at least as many bytes as UTF-16 units: count only when it could pass.
        if s.len() > MAX_LEN && s.encode_utf16().count() > MAX_LEN {
            return Err(self.range_error(INVALID_STRING_LENGTH));
        }
        Ok(Handle::from_raw(string::from_str(s)))
    }

    /// The string a builder holds (`StrBuf`, which `append_string` also fills). A RangeError past
    /// the string length limit.
    pub fn string_from(&mut self, b: &StrBuf) -> Result<Handle, Throw> {
        match b.finish() {
            Ok(v) => Ok(Handle::from_raw(v)),
            Err(e) => Err(self.conv_error(e)),
        }
    }

    /// Units `from..to` of the string `s` as a string. Panics, like slice indexing, when `s` is
    /// not a string or the range is not inside it.
    pub fn substring(&mut self, s: &Handle, from: usize, to: usize) -> Handle {
        let n = s.as_units().expect("substring of a string").len();
        assert!(from <= to && to <= n, "substring {from}..{to} of a string of {n} units");
        Handle::from_raw(unsafe { string::substring(s.raw().ptr(), from, to) })
    }

    /// A Latin-1 string of `len` units that `fill` writes into (they start zeroed): a result
    /// whose length is known up front is built where it will live, with no builder to copy from.
    /// A RangeError past the string length limit, or when the system refuses the memory.
    pub fn latin1_string(&mut self, len: usize, fill: impl FnOnce(&mut [u8])) -> Result<Handle, Throw> {
        if len > MAX_LEN {
            return Err(self.range_error(INVALID_STRING_LENGTH));
        }
        match string::with_latin1(len, fill) {
            Some(s) => Ok(Handle::from_raw(s)),
            None => Err(self.range_error(INVALID_STRING_LENGTH)),
        }
    }

    /// An array of these values (their references move into it).
    pub fn array(&mut self, items: Vec<Handle>) -> Handle {
        let mut items = core::mem::ManuallyDrop::new(items);
        let (p, n, cap) = (items.as_mut_ptr() as *mut Value, items.len(), items.capacity());
        unsafe {
            // A handle is its value (`repr(transparent)`), so the vector is one of values, each
            // still owning its reference; `new_array` takes them over and the buffer is freed.
            let raw = Vec::from_raw_parts(p, n, cap);
            Handle::from_raw(Value::object(new_array(raw.as_ptr(), n) as *const _))
        }
    }

    /// An array of `len` holes (`new Array(len)`), made at once; `None` past the most holes one
    /// operation may make (`object::MAX_GAP`), which the caller makes as JS does (an array whose
    /// `length` is set) and the VM refuses.
    pub fn array_of_holes(&mut self, len: u64) -> Option<Handle> {
        (len <= crate::object::MAX_GAP as u64).then(|| Handle::from_raw(Value::object(unsafe { crate::object::new_holes(len as usize) } as *const _)))
    }

    /// A plain object with no properties.
    pub fn object(&mut self) -> Handle {
        Handle::from_raw(new_object(&[]))
    }

    /// OrdinaryCreateFromConstructor: a new plain object, no properties, whose prototype is the
    /// one the VM made for `class` (its `prototype`), or, when `new` named a subclass (`class E
    /// extends Error`, then `new E()`), that subclass's `prototype`. What a class's constructor
    /// makes its instance with. Panics when the realm did not register `class` (a builtin's bug).
    pub fn new_instance(&mut self, class: &'static Class) -> Handle {
        let proto = class_entry(class);
        Handle::from_raw(unsafe { func::native_instance(proto, self.0.native.new_target) })
    }

    /// A new error of this kind with this message, not thrown (`error` throws one).
    pub fn new_error(&mut self, kind: Kind, msg: &str) -> Result<Handle, Throw> {
        let m = self.string(msg)?;
        Ok(Handle::from_raw(new_error(kind, Some(m.into_raw()))))
    }

    // -----------------------------------------------------------------------------------------
    // Conversions (`string::convert`). Fallible: an object converts through ToPrimitive, which
    // runs its `valueOf` / `toString`, which can throw.

    /// ToNumber.
    #[inline(always)]
    pub fn to_number(&mut self, v: &Handle) -> Result<f64, Throw> {
        match v.as_f64() {
            Some(f) => Ok(f),
            None => self.to_number_slow(v),
        }
    }

    #[cold]
    #[inline(never)]
    fn to_number_slow(&mut self, v: &Handle) -> Result<f64, Throw> {
        // A primitive (an omitted argument's undefined, mostly) needs no place to run JS: this is
        // the path of every optional numeric argument left out (`indexOf(x)`), measured.
        if !v.raw().is_object() {
            return Ok(convert::primitive_number(self.vm(), v.raw())?);
        }
        let js = self.js();
        Ok(convert::to_number(js, v.raw())?)
    }

    /// ToInt32.
    #[inline(always)]
    pub fn to_int32(&mut self, v: &Handle) -> Result<i32, Throw> {
        if v.raw().is_int() {
            return Ok(v.raw().as_int());
        }
        Ok(to_int32(self.to_number(v)?))
    }

    /// ToIntegerOrInfinity: an integer-valued double (never -0), or an infinity.
    #[inline(always)]
    pub fn to_integer_or_infinity(&mut self, v: &Handle) -> Result<f64, Throw> {
        Ok(to_integer_or_infinity(self.to_number(v)?))
    }

    /// ToLength: 0 ..= 2^53 - 1.
    pub fn to_length(&mut self, v: &Handle) -> Result<u64, Throw> {
        Ok(to_length(self.to_number(v)?))
    }

    /// ToString, as a string value.
    pub fn to_string(&mut self, v: &Handle) -> Result<Handle, Throw> {
        let js = self.js();
        Ok(Handle::from_raw(convert::to_string(js, v.raw())?))
    }

    /// ToPropertyKey: a symbol as it is, anything else its string (an object through ToPrimitive
    /// with the hint string, which may give a symbol): the key `has_own`, `get_key` and the other
    /// keyed methods take, converted once, where the spec converts it before a step that could
    /// observe the order.
    pub fn to_property_key(&mut self, v: &Handle) -> Result<Handle, Throw> {
        if v.is_symbol() || v.is_string() {
            return Ok(v.clone());
        }
        let js = self.js();
        Ok(Handle::from_raw(convert::key_value(js, v.raw())?))
    }

    /// ToPrimitive(v, hint): `v` itself when it is no object; else what its
    /// `[Symbol.toPrimitive]` returns, or OrdinaryToPrimitive's result (`valueOf` and `toString`
    /// in the hint's order). What `new Date(value)` converts its argument with.
    pub fn to_primitive(&mut self, v: &Handle, hint: super::Hint) -> Result<Handle, Throw> {
        let js = self.js();
        Ok(Handle::from_raw(unsafe { string::primitive::to_primitive(js, v.raw(), hint) }?))
    }

    /// OrdinaryToPrimitive(o, hint) of an object `o`: `valueOf` then `toString` (`toString` first
    /// for the string hint), the first that returns a primitive; a TypeError when neither does.
    /// What a `[Symbol.toPrimitive]` method that only picks the order does (`Date`'s). Panics
    /// when `o` is no object (the caller's check, with its own message).
    pub fn ordinary_to_primitive(&mut self, o: &Handle, hint: super::Hint) -> Result<Handle, Throw> {
        assert!(o.is_object(), "OrdinaryToPrimitive of a value that is no object");
        let js = self.js();
        match unsafe { string::primitive::ordinary(js, o.raw(), hint) }? {
            string::primitive::Prim::Value(p) => Ok(Handle::from_raw(p)),
            string::primitive::Prim::Default => Ok(Handle::from_raw(convert::default_string(js, o.raw())?)),
        }
    }

    /// ToString, as Rust text (a lone surrogate becomes U+FFFD): for output and messages.
    pub fn to_rust_string(&mut self, v: &Handle) -> Result<String, Throw> {
        let js = self.js();
        Ok(convert::to_text(js, v.raw())?)
    }

    /// ToString of `v`, appended to a builder: a string made of many parts is built once
    /// (`string_from`), not concatenated part by part. A RangeError once the builder is past the
    /// string length limit, so a long join stops there.
    pub fn append_string(&mut self, b: &mut StrBuf, v: &Handle) -> Result<(), Throw> {
        let js = self.js();
        Ok(convert::push_value(js, b, v.raw())?)
    }

    /// Marks `o` as being converted to a string until the guard drops; `None` when it already is
    /// further up (an array that contains itself), where JS engines produce the empty string
    /// instead of recursing forever. `Array.prototype.join` holds one while it joins; ToString of
    /// an array (`append_string`) checks the same marks.
    pub fn cycle_guard(&mut self, o: &Handle) -> Option<super::CycleGuard> {
        convert::CycleGuard::enter(o.raw())
    }

    // -----------------------------------------------------------------------------------------
    // Properties (the interpreter's generic paths: what JS raises, they raise)

    /// The name `text` interned, to pass to `get` / `set` many times without hashing the text
    /// each time (the VM's own names are `Name`'s constants).
    pub fn name(&mut self, text: &str) -> Name {
        Name(intern(text))
    }

    /// The name as a string value, the property key `has_property`, `create_data_property` and the
    /// other keyed methods take: made once per name and kept (`rt::atom_string`), so asking again
    /// looks nothing up.
    pub fn name_key(&mut self, name: Name) -> Handle {
        Handle::from_raw(rt::atom_string(name.0))
    }

    /// `o[name]`, the name as text or a `Name`. A name that is an array index is the element of
    /// an array or a string.
    pub fn get(&mut self, o: &Handle, name: impl Key) -> Result<Handle, Throw> {
        let js = self.js();
        Self::result(unsafe {
            match name.key() {
                // Text is looked up, not interned: a name never interned is on no object.
                KeyRef::Text(t) => interp::get_str(js, o.raw(), t),
                KeyRef::Atom(atom) => interp::get_atom(js, o.raw(), atom),
            }
        })
    }

    /// `o[name] = v`, the name as text or a `Name`.
    pub fn set(&mut self, o: &Handle, name: impl Key, v: &Handle) -> Result<(), Throw> {
        let js = self.js();
        let atom = match name.key() {
            KeyRef::Text(t) => intern(t),
            KeyRef::Atom(atom) => atom,
        };
        Self::result(unsafe { interp::set_atom(js, o.raw(), atom, v.raw()) }).map(drop)
    }

    /// `o[i]`: an array's element, a string's unit, the property named by the index.
    #[inline(always)]
    pub fn get_index(&mut self, o: &Handle, i: u64) -> Result<Handle, Throw> {
        if let Some(a) = o.array() {
            unsafe {
                if i < (*a).len as u64 {
                    let v = *(*a).elems.add(i as usize);
                    incref_if_heap(v);
                    return Ok(Handle::from_raw(v));
                }
            }
        }
        let js = self.js();
        Self::result(unsafe { interp::get_elem_slow(js, o.raw(), Value::integer(i as i64)) })
    }

    /// `o[i] = v`: an array's element (below or at its length: one past it appends), the
    /// property named by the index on another object; what JS raises on a primitive. A dense
    /// array's element takes `v` converted to its kind (`dense.rs`).
    #[inline(always)]
    pub fn set_index(&mut self, o: &Handle, i: u64, v: &Handle) -> Result<(), Throw> {
        if let Some(a) = o.array() {
            unsafe {
                if i < (*a).len as u64 {
                    match crate::dense::kind(a) {
                        None => {
                            let x = v.clone().into_raw();
                            interp::set((*a).elems.add(i as usize), x);
                            return Ok(());
                        }
                        Some(kind) => {
                            if let Some(x) = crate::structs::value_of_kind(kind, v.raw()) {
                                *(*a).elems.add(i as usize) = x;
                                return Ok(());
                            }
                        }
                    }
                }
            }
        }
        let js = self.js();
        Self::result(unsafe { interp::set_elem_slow(js, o.raw(), Value::integer(i as i64), v.raw()) }).map(drop)
    }

    /// HasProperty(o, i), on the value as it is: a primitive other than a string has no index
    /// properties (ToObject is the builtin's step, before this).
    #[inline(always)]
    pub fn has_index(&mut self, o: &Handle, i: u64) -> Result<bool, Throw> {
        if let Some(a) = o.array()
            && i < unsafe { (*a).len } as u64
        {
            return Ok(true);
        }
        Ok(unsafe { interp::has_index(o.raw(), i) })
    }

    /// LengthOfArrayLike: ToLength(o.length); an array's or a string's own length.
    #[inline(always)]
    pub fn length_of_array_like(&mut self, o: &Handle) -> Result<u64, Throw> {
        if let Some(a) = o.array() {
            return Ok(unsafe { (*a).len } as u64);
        }
        if let Some(u) = o.as_units() {
            return Ok(u.len() as u64);
        }
        let js = self.js();
        let len = Self::result(unsafe { interp::get_atom(js, o.raw(), ATOM_LENGTH) })?;
        self.to_length(&len)
    }

    /// Appends `values` (borrowed; `o` takes its own counts) as `Array.prototype.push` does and
    /// returns the new length: an array grows by them; anything else goes through
    /// `o[length] = v` for each and `o.length = ` the new length, even when there are none.
    #[inline(always)]
    pub fn push(&mut self, o: &Handle, values: &[Handle]) -> Result<u64, Throw> {
        // An array with holes too: appending reads no element.
        if o.is_array() {
            unsafe {
                let a = o.raw().ptr::<crate::object::Array>();
                // An array's length stays below 2^32 - 1, JS's limit (and a u32). A closed
                // array's elements are added one by one, each refused as an assignment is.
                if ((*a).len as usize + values.len()) < u32::MAX as usize && crate::object::array_closed(a) == 0 {
                    match crate::dense::kind(a) {
                        None => {
                            for v in values {
                                if let Err(e) = array_push(a, v.clone().into_raw()) {
                                    return Err(self.grow_error(e));
                                }
                            }
                            return Ok((*a).len as u64);
                        }
                        // A dense array's numbers, converted to its kind; anything else is
                        // converted by the generic path, which can run code.
                        Some(kind) if values.iter().all(|v| v.raw().to_f64().is_some()) => {
                            for v in values {
                                if let Err(e) = array_push(a, crate::structs::value_of_kind(kind, v.raw()).unwrap()) {
                                    return Err(self.grow_error(e));
                                }
                            }
                            return Ok((*a).len as u64);
                        }
                        Some(_) => {}
                    }
                }
            }
        }
        self.push_slow(o, values)
    }

    /// The RangeError of an array that could not grow (`object::Grow`).
    #[cold]
    #[inline(never)]
    fn grow_error(&mut self, e: crate::object::Grow) -> Throw {
        unsafe { e.throw(self.vm()) };
        Throw::pending()
    }

    #[cold]
    #[inline(never)]
    fn push_slow(&mut self, o: &Handle, values: &[Handle]) -> Result<u64, Throw> {
        let dense = o.is_array() && unsafe { crate::dense::kind(o.raw().ptr()) }.is_some();
        if o.is_array() && !dense && unsafe { crate::object::array_closed(o.raw().ptr()) } == 0 {
            return Err(self.range_error("Invalid array length"));
        }
        let mut len = self.length_of_array_like(o)?;
        let n = values.len() as u64;
        if len + n > MAX_SAFE_INTEGER {
            return Err(self.type_error(&format!(
                "Pushing {n} elements on an array-like of length {len} is disallowed, as the total surpasses 2**53-1"
            )));
        }
        for v in values {
            self.set_index(o, len, v)?;
            len += 1;
        }
        self.set(o, Name::LENGTH, &Handle::integer(len as i64))?;
        Ok(len)
    }

    /// Removes an array's last element and returns it (undefined when it is empty). Another
    /// object takes `Array.prototype.pop`'s steps (`pop_generic`).
    pub fn pop(&mut self, o: &Handle) -> Result<Handle, Throw> {
        if !o.is_array() {
            return self.pop_generic(o);
        }
        unsafe {
            let a = o.raw().ptr::<crate::object::Array>();
            if (*a).len == 0 {
                return Ok(Handle::undefined());
            }
            // A sealed array's last element cannot be deleted (a frozen one's `length` cannot
            // be written either: the same refusal comes first in JS).
            if crate::object::array_closed(a) & crate::object::SEALED != 0 {
                let js = self.js();
                interp::delete_key(js, o.raw(), Value::int(((*a).len - 1) as i32));
                return Err(Throw::pending());
            }
            // A hole: what the prototypes have at the index is read first (Get, then delete).
            let last = (*a).len - 1;
            if !crate::object::array_has(a, last) {
                let js = self.js();
                let v = Self::result(interp::get_elem_slow(js, o.raw(), Value::integer(last as i64)))?;
                crate::object::decref_if_heap(crate::object::array_pop(a));
                return Ok(v);
            }
            // The element leaves the array with its reference, which the handle now owns.
            Ok(Handle::from_raw(crate::object::array_pop(a)))
        }
    }

    /// `Array.prototype.pop` on an object that is no array (an array-like): its last index read,
    /// then deleted (DeletePropertyOrThrow), then `length` set one less; `length` set to 0 and
    /// undefined when it had none.
    #[cold]
    #[inline(never)]
    fn pop_generic(&mut self, o: &Handle) -> Result<Handle, Throw> {
        let len = self.length_of_array_like(o)?;
        if len == 0 {
            self.set(o, Name::LENGTH, &Handle::int(0))?;
            return Ok(Handle::undefined());
        }
        let last = Handle::integer(len as i64 - 1);
        let v = self.get_key(o, &last)?;
        self.delete(o, &last)?;
        self.set(o, Name::LENGTH, &last)?;
        Ok(v)
    }

    // -----------------------------------------------------------------------------------------
    // Calling back into JS

    /// `f.call(this, ...args)`: runs a JS function (or a native one) to its end, nested in this
    /// call. An exception it does not catch comes back as `Err` with the value still pending, so
    /// `?` hands it on to the caller's handlers; `catch` takes it instead. A TypeError when `f` is
    /// not callable, a RangeError when the nesting is too deep.
    pub fn call(&mut self, f: &Handle, this: &Handle, args: &[Handle]) -> Result<Handle, Throw> {
        // A handle is its value (`repr(transparent)`). `Js::call` puts this call's record back
        // after the natives called inside wrote theirs.
        let raw = unsafe { core::slice::from_raw_parts(args.as_ptr() as *const Value, args.len()) };
        let js = self.js();
        Self::result(unsafe { js.call(f.raw(), this.raw(), raw) })
    }

    /// `f.bind(this, ...args)`: a bound function (the VM's kind of function: calling it calls `f`
    /// with `this` and `args` before its own arguments; `new` on it constructs `f`). A TypeError
    /// when `f` is not callable.
    pub fn bind(&mut self, f: &Handle, this: &Handle, args: &[Handle]) -> Result<Handle, Throw> {
        if !f.is_callable() {
            return Err(self.type_error("Bind must be called on a function"));
        }
        let raw = unsafe { core::slice::from_raw_parts(args.as_ptr() as *const Value, args.len()) };
        let js = self.js();
        Self::result(unsafe { func::bind(js, f.raw(), this.raw(), raw) })
    }

    /// OrdinaryHasInstance(f, v), what `Function.prototype[Symbol.hasInstance]` does: false when
    /// `f` cannot be called or `v` is no object, a bound function's target asked by `instanceof`,
    /// else whether `f.prototype` is on `v`'s chain (a TypeError when it is no object).
    pub fn ordinary_has_instance(&mut self, f: &Handle, v: &Handle) -> Result<bool, Throw> {
        let js = self.js();
        Self::result(unsafe { crate::error::ordinary_has_instance(js, f.raw(), v.raw()) }).map(|b| b.to_boolean())
    }

    /// JS's stack-overflow RangeError once the native stack has grown past the VM's budget, for a
    /// builtin that recurses on its own (`flat`, `JSON.stringify`): `call` and the conversions
    /// check the same budget.
    #[inline(always)]
    pub fn check_stack(&mut self) -> Result<(), Throw> {
        if rt::stack_exhausted() {
            return Err(self.range_error(STACK_OVERFLOW));
        }
        Ok(())
    }

    // -----------------------------------------------------------------------------------------
    // Exceptions. Out of line and cold: inlined, building the error object would weigh on the
    // hot path of every builtin that can throw (measured on `push`: a heavier prologue).

    /// Throws `v`.
    #[cold]
    #[inline(never)]
    pub fn throw(&mut self, v: Handle) -> Throw {
        self.0.throw(v.into_raw());
        Throw::pending()
    }

    /// Throws a new error of this kind with this message.
    #[cold]
    #[inline(never)]
    pub fn error(&mut self, kind: Kind, msg: &str) -> Throw {
        self.0.throw_error(kind, msg);
        Throw::pending()
    }

    #[cold]
    #[inline(never)]
    pub fn type_error(&mut self, msg: &str) -> Throw {
        self.error(Kind::Type, msg)
    }

    #[cold]
    #[inline(never)]
    pub fn range_error(&mut self, msg: &str) -> Throw {
        self.error(Kind::Range, msg)
    }

    /// Throws the TypeError of what a program asked for that this engine does not support:
    /// `<what> is not supported by this engine` (`error::unsupported`). The program goes on only
    /// if it catches it.
    #[cold]
    #[inline(never)]
    pub fn unsupported(&mut self, what: &str) -> Throw {
        self.0.throw_unsupported(what);
        Throw::pending()
    }

    /// The RangeError of a failed conversion.
    #[cold]
    #[inline(never)]
    fn conv_error(&mut self, e: ConvError) -> Throw {
        self.0.throw_conv(e);
        Throw::pending()
    }

    /// Takes the pending exception: the builtin has caught it.
    pub fn catch(&mut self, t: Throw) -> Handle {
        let _ = t;
        Handle::from_raw(self.0.take_exception())
    }

    /// Whether ArraySpeciesCreate(o, n) is ArrayCreate(n) with nothing to ask on the way: `o` is
    /// an array of the realm's own shape (no property of its own, the realm's Array.prototype
    /// its prototype), whose `constructor` there is a data property holding the realm's native
    /// `array` (the builtins' `Array`), and no program has given any object a property under
    /// `Symbol.species` (`Runtime::hooks`), so the constructor's `get [Symbol.species]` is still
    /// the realm's, which gives it back. A few loads; when false the builtin takes the spec's
    /// steps (ECMA-262 10.4.2.3).
    #[inline(always)]
    pub fn plain_array_species(&mut self, o: &Handle, array: super::NativeFn) -> bool {
        unsafe {
            let x = o.raw();
            let rt = rt::rt();
            if !x.is_object() || (*x.ptr::<crate::object::Obj>()).shape != (*rt).array_shape || rt::hooked(rt::HOOK_SPECIES) {
                return false;
            }
            let proto = (*(*rt).array_shape).proto;
            if proto.is_null() {
                return false;
            }
            let shape = (*proto).shape;
            let (cached, at, bits) = (*rt).array_ctor;
            if cached == shape as usize {
                return (*(at as *const Value)).bits() == bits;
            }
            let Some(slot) = (*shape).find(rt::ATOM_CONSTRUCTOR) else { return false };
            if (*shape).is_accessor(slot) {
                return false;
            }
            let c = crate::object::slot_value(proto, slot);
            let ok = c.is_object()
                && (*c.ptr::<crate::object::Header>()).kind == crate::object::KIND_NATIVE
                && core::ptr::fn_addr_eq((*c.ptr::<crate::object::Native>()).f, array);
            if ok {
                (*rt).array_ctor = (shape as usize, crate::property::slot_ptr(proto, slot) as usize, c.bits());
            }
            ok
        }
    }

    /// Whether IsConcatSpreadable(o) is IsArray(o) for every `o`: no program has given any object
    /// a property under `Symbol.isConcatSpreadable` (`Runtime::hooks`; the realm gives none).
    pub fn spreadable_is_array(&mut self) -> bool {
        !rt::hooked(rt::HOOK_SPREADABLE)
    }

    /// Whether `v` is a native function the realm made for `f` (a table's entry, a class's
    /// constructor): what a builtin asks before it takes a shortcut that is right only while a
    /// method is its own (`RegExp.prototype.exec`, which `replace` would otherwise call per match).
    pub fn is_native(&mut self, v: &Handle, f: super::NativeFn) -> bool {
        let x = v.raw();
        x.is_object()
            && unsafe { (*x.ptr::<crate::object::Header>()).kind == crate::object::KIND_NATIVE }
            && core::ptr::fn_addr_eq(unsafe { (*x.ptr::<crate::object::Native>()).f }, f)
    }

}

