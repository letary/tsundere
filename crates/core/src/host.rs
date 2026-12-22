//! What an embedder that is not a builtin needs of the VM: the doors `crates/capi` (the C API)
//! is written with.
//!
//! - **Values as words.** A `Handle` is one 64-bit word; the host keeps values as those words
//!   (`into_bits` / `from_bits`), with the counts the handle had.
//! - **A `Cx` outside a native call** (`Vm::enter`). A builtin gets its `Cx` from the call it
//!   serves. The host calls in at any time: when no JS runs, its operations work at the bottom
//!   of the register stack, as `Vm::call` does; from inside one of its own functions, above
//!   that call's arguments, as any native's.
//! - **A function with data** (`function`). A builtin is a plain `fn`. The host's is a C
//!   function with a pointer and an integer of its own, which live in a `HostFn` the function
//!   object owns; every such object runs one `NativeFn`, `trampoline`, which finds its own
//!   object in the callee slot of the call window and calls through.
//! - **An object with the host's pointer** (`object` / `opaque`): a host object (`object::HOST`)
//!   whose data is the pointer, its class and the finalizer; or with data of any Rust type
//!   (`Cx::new_object_with_prototype`), read back through `data`.
//! - **Bytes of the host's** (`external_buffer`): an ArrayBuffer over the host's memory, which
//!   the host gets back when the buffer is freed.
//!
//! `crates/capi` and `tsundere-vm`'s embedding API are both written with these doors (and the
//! shared layer of `tsundere-vm` above them).

use crate::native::{Args, Class, Cx, Handle, Realm, Throw};
use crate::object::{Header, KIND_NATIVE, Native, decref_if_heap, host_data};
use crate::rt;
use crate::typedarray;
use crate::value::Value;
use crate::vm::{Module, Vm};
use core::ffi::c_void;

/// The host's function: `this` and the arguments are borrowed words, the result is an owned
/// word, or `EXCEPTION`'s after a throw.
pub type HostCall = unsafe extern "C" fn(context: *mut c_void, data: *mut c_void, magic: i32, this: u64, argc: i32, argv: *const u64) -> u64;

/// A host function's fast entry (`HostFn::fast`): the function's call with the arguments as the VM
/// holds them (`argc` borrowed words at `argv`) and no `this` (the function reads none), its
/// result as an owned word, or `EXCEPTION`'s with what it threw pending: what `HostFn::call` does
/// for such a call, in every observable way. One shape for every function, whatever its
/// parameters: the entry is the embedder's, made for the function's signature (`tsundere-vm`'s
/// typed functions take numbers, booleans and views of typed arrays as they are and call the
/// ordinary path for anything else), so the VM needs no code of its own per signature.
///
/// Its caller keeps the function object and the arguments alive and where they are for the call
/// (its window does, or the slots compiled code lends them in), and has nothing it needs past the
/// arguments on the register stack (the frame rules); `argv` is never null, with no argument too.
/// The entry makes the VM enterable itself, as a native's call is (`Vm::native_call_at`), before
/// it can enter it: its caller does not touch the VM.
pub type FastCall = unsafe extern "C" fn(data: *mut c_void, argv: *const u64, argc: usize) -> u64;
/// Called with the pointer once, when what carried it is freed. It runs no JS.
pub type Finalizer = unsafe extern "C" fn(data: *mut c_void);

/// The host's listener for rejections: called when a promise is rejected while nothing handles
/// it (`handled` false), and again with the same promise when a handler is added later
/// (`handled` true). Both values are borrowed for the call. It may call back into the VM.
pub type RejectionHook = unsafe extern "C" fn(data: *mut c_void, promise: u64, reason: u64, handled: bool);

/// What a host function object carries.
pub struct HostFn {
    /// What the function gets as its first argument: the embedder's handle of the context the
    /// function was made in (the C API's `tsun_context`).
    pub context: *mut c_void,
    pub call: HostCall,
    pub data: *mut c_void,
    pub magic: i32,
    pub finalizer: Option<Finalizer>,
    /// The function's signature when the embedder declared one (a typed function of
    /// `tsundere-vm`), null otherwise. It lives as long as `data` (whose owner keeps it), so as
    /// long as the function object: what compiled code reads to call the function directly.
    pub signature: *const Signature,
    /// The function's fast entry (`FastCall`), or `None`: what the interpreter's `CallH` and
    /// compiled code call instead of `call` (with no window to read the callee and `this` from).
    /// Takes `data`.
    pub fast: Option<FastCall>,
}

/// What a parameter of a typed host function is, or its result: the declaration an embedder makes
/// once (`tsundere-vm`'s typed functions), and what compiled code would convert inline to call the
/// function with raw numbers. Which JS values each kind accepts, and how they convert, is the
/// embedder's contract (`tsundere-vm`, "Typed functions").
#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum TypeKind {
    /// Not an argument: the context the function was made in.
    Context,
    /// Not one argument: all those from its place on.
    Rest,
    /// A number, as a double (ToNumber).
    F64,
    /// A number, as the nearest single (ToNumber, then rounded).
    F32,
    /// ToInt32.
    I32,
    /// ToUint32.
    U32,
    /// ToInt16.
    I16,
    /// ToUint16.
    U16,
    /// ToInt8.
    I8,
    /// ToUint8.
    U8,
    /// A number truncated to a 64-bit integer, saturating (NaN is 0).
    I64,
    /// The same, unsigned.
    U64,
    /// ToBoolean.
    Bool,
    /// ToString, the text lent for the call (`elem` 1: copied with a NUL after it, a C string).
    Str,
    /// ToString, the text the host's own.
    String,
    /// Any value, as it is.
    Value,
    /// The elements of a typed array (`elem`: its element kind, `Elem`'s number), lent for the
    /// call; `MUTABLE` when written.
    View,
    /// An instance of a host class.
    Host,
    /// A function, kept for later calls.
    Callback,
    /// Any value, kept for later.
    Persistent,
    /// An object read as a struct's numbers (`elem`: how many fields).
    Struct,
    /// A result only: undefined.
    Undefined,
    /// A result only: an array of `elem` values (a tuple).
    Array,
    /// A result only: a value made in the call's context (a host object, a kept value, ...).
    Made,
}

/// A parameter's or a result's type in a `Signature`: its kind, the element kind of a view
/// (`Elem`'s number) or the size of a struct or a tuple, and its flags (`OPTIONAL`, `MUTABLE`,
/// `THIS`).
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct TypeDesc {
    pub kind: TypeKind,
    pub elem: u8,
    pub flags: u8,
}

impl TypeDesc {
    /// A parameter that may be absent, undefined or null (a Rust `Option`).
    pub const OPTIONAL: u8 = 1;
    /// A view the function writes.
    pub const MUTABLE: u8 = 2;
    /// Read from `this`, not from the arguments.
    pub const THIS: u8 = 4;

    pub const fn of(kind: TypeKind) -> TypeDesc {
        TypeDesc { kind, elem: 0, flags: 0 }
    }
}

/// A typed host function's signature (`HostFn::signature`): its parameters in order (those of
/// kind `Context`, `Rest` and those flagged `THIS` take no argument), its result, how many
/// arguments it requires, and what it does when called with fewer.
#[repr(C)]
#[derive(Debug)]
pub struct Signature {
    pub params: &'static [TypeDesc],
    pub result: TypeDesc,
    /// The arguments before which none is optional: a call with fewer is refused or answered
    /// without a call (`MISSING_EMPTY`).
    pub required: u8,
    /// `LEAF`, `FALLIBLE`, `MISSING_EMPTY`.
    pub flags: u8,
    /// The function as compiled code would call it, or null when its parameters are not all
    /// numbers and booleans (and for every typed function of `tsundere-vm` built without its JIT,
    /// the `dere` feature: compiled code is the one caller): `extern "C" fn(data, status: *mut
    /// u32, a1, ..., an) -> r`, each
    /// argument and the result in its raw form (`F64` a double, `F32` a single, `I32` / `U32` /
    /// ... an integer of that width, `Bool` a byte 0 or 1, `Undefined` nothing). `data` is the
    /// `HostFn`'s; `status` is left alone on success and set to 1 when the function threw (the
    /// exception pending in the VM) or 2 when it panicked (the panic kept for the host's
    /// outermost call). The contract a caller keeps is the embedder's: compiled code calls it for
    /// a function a module imports, the VM made enterable first (the repository's
    /// docs/host-imports.md, "The unboxed call").
    pub raw: *const (),
}

impl Signature {
    /// The function promises not to enter the engine (it makes no value, calls nothing): the
    /// embedder bars every entry while it runs.
    pub const LEAF: u8 = 1;
    /// The function can throw (its result is a Rust `Result`).
    pub const FALLIBLE: u8 = 2;
    /// A call with fewer arguments than `required` is answered with the result type's empty value
    /// (undefined, 0, false, "", null) and the function is not called; without the flag it is a
    /// TypeError.
    pub const MISSING_EMPTY: u8 = 4;
}

// SAFETY: a signature is immutable data: its pointers are to static data and to a function.
unsafe impl Sync for Signature {}
unsafe impl Send for Signature {}

/// The signature of a host function made with one (`HostFn::signature`); `None` for any other
/// value. Good while the function lives.
pub fn signature(f: &Handle) -> Option<*const Signature> {
    let v = f.raw();
    if !v.is_object() {
        return None;
    }
    unsafe {
        if (*v.ptr::<Header>()).kind != KIND_NATIVE {
            return None;
        }
        let host = (*v.ptr::<Native>()).host;
        (!host.is_null() && !(*host).signature.is_null()).then(|| (*host).signature)
    }
}

/// The `HostFn::data` of a host function: what a raw entry (`Signature::raw`) takes first. `None`
/// for any other value.
pub fn function_data(f: &Handle) -> Option<*mut c_void> {
    let v = f.raw();
    if !v.is_object() {
        return None;
    }
    unsafe {
        if (*v.ptr::<Header>()).kind != KIND_NATIVE {
            return None;
        }
        let host = (*v.ptr::<Native>()).host;
        (!host.is_null()).then(|| (*host).data)
    }
}

/// Reads the first `names.len()` properties of `v` into `out` when `v` is an ordinary object
/// whose shape's first keys are those names, in order, each an inline data slot that holds a
/// number: a class's instance with those fields first, or an object literal of those names. False, `out` partly
/// written, for anything else (the caller reads the properties the generic way). No JS runs.
pub fn numbers_of(v: &Handle, names: &[crate::native::Name], out: &mut [f64]) -> bool {
    let x = v.raw();
    if !x.is_object() || names.len() > out.len() {
        return false;
    }
    unsafe {
        if (*x.ptr::<Header>()).kind != crate::object::KIND_OBJECT {
            return false;
        }
        let o = x.ptr::<crate::object::Object>();
        let shape = &*(*o).obj.shape;
        if shape.dict || names.len() > shape.inline_cap as usize || shape.keys.len() < names.len() {
            return false;
        }
        for (i, n) in names.iter().enumerate() {
            if shape.keys[i] != n.0 || shape.is_accessor(i) {
                return false;
            }
            match (*crate::object::inline_slots(o).add(i)).to_f64() {
                Some(f) => out[i] = f,
                None => return false,
            }
        }
        true
    }
}

/// The class a host makes values of from numbers (`struct_fields`, `new_struct`): a base class's
/// constructor with a layout (a class of a TypeScript source or a bundler's tree: docs/objects.md,
/// "Class layouts"), whose fields are the ones it lists itself. Its function and those fields.
///
/// # Safety
///
/// `c` is a live value.
unsafe fn value_class(c: Value) -> Option<(*mut crate::vm::Proto, &'static [(u32, crate::vm::Ty)])> {
    use crate::func::{CLASS, DERIVED};
    unsafe {
        if !c.is_object() || (*c.ptr::<Header>()).kind != crate::object::KIND_CLOSURE {
            return None;
        }
        let p = (*c.ptr::<crate::object::Closure>()).proto as *mut crate::vm::Proto;
        if p.is_null() {
            return None;
        }
        // The function lives as long as the closure: so does its list.
        let base = (*p).flags & (CLASS | DERIVED) == CLASS && !(&(*p).layout_fields).is_empty();
        base.then(|| (p, &*(&raw const *(*p).layout_fields)))
    }
}

/// The fields of a class whose values a host makes from numbers (`value_class`: a base class with a
/// layout), when `ctor` is its constructor: each field's name and whether it holds a number (a
/// typed field, `f64` / `i32`), in slot order. `None` for any other value. No JS runs.
pub fn struct_fields(ctor: &Handle) -> Option<Vec<(crate::native::Name, bool)>> {
    unsafe {
        let (_, fields) = value_class(ctor.raw())?;
        Some(fields.iter().map(|&(atom, ty)| (crate::native::Name(atom), ty != crate::vm::Ty::Dyn)).collect())
    }
}

/// A new instance of the class `ctor` (`struct_fields` gives its fields) as `new` makes one, of the
/// context that is current, its constructor not run: its first fields these numbers, each as its
/// slot holds one (a double, or the int32 `x | 0`), any other field at its zero (undefined for one
/// that holds any value). What a host makes when it returns a class's value. `None` when `ctor` is
/// no such class's constructor, has fewer number fields first than `values`, or its instances get
/// another shape: its `prototype` is no object, or (its layout is proved under the prototype
/// epoch) the layout `new` gives them now is not that of exactly its fields, a name left out for a
/// property up its prototype chain, a class above it in the chain (docs/objects.md, "Class
/// layouts"). No JS runs.
pub fn new_struct(ctor: &Handle, values: &[f64]) -> Option<Handle> {
    unsafe { make_value(ctor.raw(), values) }
}

/// `new_struct` of the constructor `c` (borrowed).
///
/// # Safety
///
/// `c` is a live value.
unsafe fn make_value(c: Value, values: &[f64]) -> Option<Handle> {
    unsafe {
        let (p, fields) = value_class(c)?;
        if fields.len() < values.len() || fields[..values.len()].iter().any(|(_, ty)| *ty == crate::vm::Ty::Dyn) {
            return None;
        }
        let o = crate::func::new_this(c);
        let h = Handle::from_raw(o);
        if (*o.ptr::<Header>()).kind != crate::object::KIND_OBJECT {
            return None;
        }
        let obj = o.ptr::<crate::object::Object>();
        let shape = (*obj).obj.shape;
        // An instance has its fields where they are listed only in the layout of exactly them
        // (`Proto::layout_fields`).
        if !crate::structs::is_layout_of(shape, &(*p).layout_fields) {
            return None;
        }
        let kinds = (*shape).kinds.as_deref()?;
        if kinds.len() < values.len() {
            return None;
        }
        for (i, x) in values.iter().enumerate() {
            *crate::object::inline_slots(obj).add(i) = crate::structs::of_kind(kinds[i], *x);
        }
        Some(h)
    }
}

/// How a host makes the instances of a class (`new_struct`) fast (`struct_maker`, `new_struct_in`):
/// their shape, found once, good while the constructor it was found for lives, in the context it
/// was found in (the shape's prototype is the class's `prototype`, which a class cannot replace,
/// and a context's shapes go only once it is freed), while (a base class's layout depends on
/// nothing but its `prototype` and the properties of the prototype chain: `func::layout_shape`)
/// its constructor's cache holds that shape
/// under the epoch it was proved under (`Proto::inst_shape`: its prototype is this class's, so
/// the cache is this class's; any `new` of it proves the cache again), or else while the cache
/// as `new` reads it says the layout of exactly its fields holds. (Two words: a third made each
/// result some 6 ns slower, x64, as the maker is copied out of its cell.)
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct StructMaker {
    shape: *const crate::shape::Shape,
    /// The class's constructor.
    class: *mut crate::object::Closure,
}

/// The maker of the instances `new_struct(ctor, values)` makes for `n` values, found by making one
/// (and freeing it); `None` where `new_struct` makes none. Of the current context. No JS runs.
pub fn struct_maker(ctor: &Handle, n: usize) -> Option<StructMaker> {
    let zeros = [0.0; crate::structs::MAX_FIELDS];
    let made = new_struct(ctor, zeros.get(..n)?)?;
    // SAFETY: an object `new_struct` made, alive while `made` is; the constructor is a closure
    // (`value_class`).
    unsafe {
        let shape = (*made.raw().ptr::<crate::object::Obj>()).shape;
        Some(StructMaker { shape, class: ctor.raw().ptr::<crate::object::Closure>() })
    }
}

/// A new instance as `new_struct` makes one, of the class `maker` was found for: its first fields
/// these numbers (each as its slot holds one), any other at its zero. `None` where `new_struct`
/// makes none now: a class whose instances no longer get the layout of exactly its fields (a
/// property of a field's name put up its prototype chain since; the host makes the value another
/// way). No JS runs.
///
/// # Safety
///
/// `maker` is good (`StructMaker`) in the current context, and was found for at least as many
/// values.
#[inline]
pub unsafe fn new_struct_in(maker: StructMaker, values: &[f64]) -> Option<Handle> {
    unsafe {
        let p = (*maker.class).proto;
        if (*p).inst_shape as *const crate::shape::Shape == maker.shape && *(*p).inst_epoch_at == (*p).inst_epoch {
            return Some(value_of_shape(maker.shape as *mut crate::shape::Shape, values));
        }
        class_value(maker.class, values)
    }
}

/// `new_struct_in` of a class whose constructor's cache is another's now (its epoch
/// moved, another evaluation of the class made an instance): the shape
/// `new` gives the class's instances now, while it is the layout of exactly its fields (the cache
/// `new` keeps: `func::cached_shape`, `Proto::inst_whole`); else what `new_struct` makes, which
/// proves the layout anew (and fills the cache), or nothing.
///
/// # Safety
///
/// `class` is a live closure of a class's constructor (`value_class`).
#[cold]
#[inline(never)]
unsafe fn class_value(class: *mut crate::object::Closure, values: &[f64]) -> Option<Handle> {
    unsafe {
        match crate::func::cached_shape(class) {
            Some(s) if (*(*class).proto).inst_whole != 0 => Some(value_of_shape(s, values)),
            _ => make_value(Value::object(class as *const Header), values),
        }
    }
}

/// A new instance of `shape` (a class's layout, of its numbers' kinds first, at least as many as
/// `values`): its first fields these numbers (each as its slot holds one), any other at its zero.
///
/// # Safety
///
/// `shape` is a live shape of the current context's, with at least `values.len()` number fields
/// first.
#[inline(always)]
unsafe fn value_of_shape(shape: *mut crate::shape::Shape, values: &[f64]) -> Handle {
    use crate::object::{KIND_OBJECT, OBJECT_HEAD, Obj, Object, incref, inline_slots};
    unsafe {
        let cap = (*shape).inline_cap as usize;
        let o = rt::alloc_cell(OBJECT_HEAD + 8 * cap) as *mut Object;
        o.write(Object { obj: Obj { hdr: Header { rc: 1, kind: KIND_OBJECT, a: 0, b: 0, c: 0 }, shape }, extra: core::ptr::null_mut() });
        let slots = inline_slots(o);
        match (*shape).kinds.as_deref() {
            Some(kinds) => {
                for (i, k) in kinds.iter().enumerate() {
                    *slots.add(i) = match values.get(i) {
                        Some(x) => crate::structs::of_kind(*k, *x),
                        None => crate::structs::zero(*k),
                    };
                }
            }
            // (A layout of no number's field: no value is written to it.)
            None => {
                for i in 0..(*shape).keys.len() {
                    *slots.add(i) = Value::UNDEFINED;
                }
            }
        }
        if (*shape).counted {
            incref(Value::object((*shape).proto as *const Header));
        }
        Handle::from_raw(Value::object(o as *const Header))
    }
}

impl Drop for HostFn {
    fn drop(&mut self) {
        if let Some(f) = self.finalizer {
            unsafe { f(self.data) };
        }
    }
}

/// The bits of `EXCEPTION`: what a host function returns after a throw, and what the C API
/// returns for one.
pub const EXCEPTION: u64 = Value::EXCEPTION.0;

/// The word of a handle; the count it held goes with the word.
pub fn into_bits(h: Handle) -> u64 {
    h.into_raw().0
}

/// The word of a handle, borrowed: no count moves (the word is good while the handle lives).
pub fn bits(h: &Handle) -> u64 {
    h.raw().0
}

/// The handle of a word.
///
/// # Safety
///
/// `bits` is the word of a live value (not `EXCEPTION`), and the caller gives up one count of it.
pub unsafe fn from_bits(bits: u64) -> Handle {
    Handle::from_raw(Value(bits))
}

/// A word seen as a handle, with no count taken or given.
///
/// # Safety
///
/// `*bits` is the word of a value that stays alive for `'a`.
pub unsafe fn borrow<'a>(bits: &'a u64) -> &'a Handle {
    unsafe { Handle::borrow(bits as *const u64 as *const Value) }
}

/// Words seen as handles (`borrow`, for each).
///
/// # Safety
///
/// As `borrow`.
pub unsafe fn borrow_all<'a>(bits: &'a [u64]) -> &'a [Handle] {
    unsafe { core::slice::from_raw_parts(bits.as_ptr() as *const Handle, bits.len()) }
}

impl Vm {
    /// `Vm::new`, or `None` when a VM exists already, on this thread or another (where `new`
    /// panics, or waits for it). A VM another thread makes at the same moment can still come
    /// first: this one then waits for it to be dropped, as `new` does.
    pub fn try_new(realm: &'static Realm) -> Option<Box<Vm>> {
        if crate::vm::VM_LIVE.load(core::sync::atomic::Ordering::Relaxed) {
            return None;
        }
        Some(Vm::new(realm))
    }

    /// Whether JS runs (or a job): the host is being called from inside one of its functions,
    /// below which the VM's frames wait.
    pub fn is_running(&self) -> bool {
        self.running()
    }

    /// The VM continues on the calling thread, which owns the runtime from now on (rt.rs): the
    /// thread that made the VM (or last adopted it) is just another thread to it afterwards, which
    /// waits to compile or load a file as any other does. What else of the VM is the thread's:
    /// nothing. The native stack budget is measured from each of the host's outermost calls
    /// (`enter`, `call`), on whatever thread makes them; the JIT keeps its compiler state per
    /// thread, and code it compiled stays valid after that thread ends.
    ///
    /// # Safety
    ///
    /// The thread that used the VM until now no longer does: it is not inside a call into it, and
    /// everything it did with the VM and the runtime happens before this call (the host's
    /// hand-over synchronizes the two threads). Nothing of the VM (a `Handle`, a word) is used on
    /// that thread afterwards.
    pub unsafe fn adopt_thread(&mut self) {
        assert!(!self.running(), "a VM handed to another thread while JS runs on it");
        // SAFETY: the VM holds the runtime; the caller's promise is `hand_over`'s.
        unsafe { rt::hand_over() };
    }

    /// Runs `f` with a `Cx`, wherever the host is: at its own level (no JS runs: the operations
    /// of `f` work at the bottom of the register stack, and the native stack budget is measured
    /// from here), or inside one of its functions (the `Cx` is that call's).
    ///
    /// What `f` does is the host's: a JS function it calls or constructs, or that one of its
    /// operations runs (a getter, a setter, a `toString`), is entered in the context it was made
    /// in (`context.rs`, "Calls"), whichever context `f` was entered in.
    pub fn enter<R>(&mut self, f: impl FnOnce(&mut Cx) -> R) -> R {
        crate::vm::check_broken();
        let host = core::mem::replace(&mut self.host_call, true);
        if self.running() {
            let r = f(unsafe { Cx::of(self) });
            self.host_call = host;
            return r;
        }
        self.collect_if_grown();
        unsafe {
            (*rt::rt()).stack_limit = rt::stack_position().saturating_sub(self.stack_budget());
            self.native.top = self.stack_bottom();
            self.native.new_target = Value::UNDEFINED;
            let r = f(Cx::of(self));
            (*rt::rt()).stack_limit = 0;
            self.host_call = host;
            r
        }
    }

    /// `enter` in a context (`context.rs`): it is the current one while `f` runs. At the host's own
    /// level it stays the current one; inside one of the host's functions the context the JS
    /// below runs in is put back.
    pub fn enter_in<R>(&mut self, context: u32, f: impl FnOnce(&mut Cx) -> R) -> R {
        // Measuring build: the entry's own time (outside the runs it starts) by its parts.
        #[cfg(feature = "profile")]
        let saved = crate::profile::set(crate::profile::T_SWITCH);
        let back = self.current_context();
        self.switch(context);
        #[cfg(feature = "profile")]
        crate::profile::set(crate::profile::T_ENTRY);
        let r = self.enter(f);
        if self.running() {
            #[cfg(feature = "profile")]
            crate::profile::set(crate::profile::T_SWITCH);
            self.switch(back);
        }
        #[cfg(feature = "profile")]
        crate::profile::set(saved);
        r
    }

    /// Runs a compiled module's top-level code (`run_module`), the result or the exception as
    /// handles; beside the exception, why nothing of the module ran when it did not
    /// (`vm::NotRun`: refused, or its imports do not link), `None` when it is what the module
    /// threw.
    pub fn eval(&mut self, module: Module) -> Result<Handle, (Handle, Option<crate::vm::NotRun>)> {
        self.eval_module(module).map(Handle::from_raw).map_err(|(e, why)| (Handle::from_raw(e), why))
    }

    /// `eval` in a context, as `enter_in` runs a closure in one.
    pub fn eval_in(&mut self, context: u32, module: Module) -> Result<Handle, (Handle, Option<crate::vm::NotRun>)> {
        let back = self.current_context();
        self.switch(context);
        let r = self.eval(module);
        if self.running() {
            self.switch(back);
        }
        r
    }

    /// Runs one waiting job: `None` when none waits, `Err` with what it threw. Only when no JS
    /// runs.
    pub fn run_one_job(&mut self) -> Option<Result<(), Handle>> {
        self.run_job().map(|r| r.map_err(Handle::from_raw))
    }

    /// Sets (or with `None` removes) the listener for unhandled rejections.
    pub fn set_rejection_hook(&mut self, hook: Option<RejectionHook>, data: *mut c_void) {
        self.rejection = hook.map(|h| (h, data));
    }

    /// The pending exception, if a call left one (undefined otherwise), no longer pending.
    pub fn take_pending(&mut self) -> Handle {
        Handle::from_raw(self.take_exception())
    }

    /// Makes `v` the pending exception: what a host function does before it returns
    /// `EXCEPTION`.
    pub fn set_pending(&mut self, v: Handle) {
        self.throw(v.into_raw());
    }

    /// What a fast entry does first (`FastCall`): the native call JS waits on is one of `argc`
    /// arguments at `argv`, past which nothing of the caller's is on the register stack, where an
    /// entry into the VM from the call puts its frames (as `call_native` records it).
    ///
    /// # Safety
    ///
    /// `argv` and `argc` are a fast entry's, called by the VM or compiled code.
    #[inline(always)]
    pub unsafe fn native_call_at(&mut self, argv: *const u64, argc: usize) {
        self.native.top = unsafe { argv.add(argc) } as *mut Value;
    }

    /// Where the native call JS waits on has its arguments end (`native_call_at`'s `argv` and
    /// `argc`, or what the VM's own call of a native recorded): what a host function's call
    /// reads to make the same call again on arguments of its own (`native_call_at` of this and
    /// no arguments).
    #[inline(always)]
    pub fn native_call_top(&self) -> *const u64 {
        self.native.top as *const u64
    }
}

/// The `NativeFn` of every host function. The window of a call has the callee three slots below
/// `this` (`Vm::call_at`'s picture), and every way a host function is called builds that window:
/// the iteration protocol's direct call of a native `next` leaves host functions out.
fn trampoline(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    unsafe {
        let callee = *(this as *const Handle as *const Value).sub(3);
        let host = if callee.is_object() && (*callee.ptr::<Header>()).kind == KIND_NATIVE { (*callee.ptr::<Native>()).host } else { core::ptr::null_mut() };
        if host.is_null() {
            crate::vm::internal_error("internal error: a host function called outside a call window");
        }
        // The object can be released by the call it serves (the last reference dropped by the
        // host's code): what the call needs is read first.
        let (context, call, data, magic) = ((*host).context, (*host).call, (*host).data, (*host).magic);
        let argv = args.as_slice();
        let _ = cx;
        let r = call(context, data, magic, this.raw().0, argv.len() as i32, argv.as_ptr() as *const u64);
        if r == EXCEPTION { Err(Throw::pending()) } else { Ok(Handle::from_raw(Value(r))) }
    }
}

/// A function object named `name` that calls `f`.
pub fn function(name: &str, length: u8, f: HostFn) -> Handle {
    let v = crate::vm::new_native(name, trampoline, length);
    unsafe { (*v.ptr::<Native>()).host = Box::into_raw(Box::new(f)) };
    Handle::from_raw(v)
}

/// The data of an object the host made (`object`).
struct Opaque {
    class: u32,
    data: *mut c_void,
    finalizer: Option<Finalizer>,
}

impl crate::native::Trace for Opaque {}

impl Drop for Opaque {
    fn drop(&mut self) {
        if let Some(f) = self.finalizer {
            unsafe { f(self.data) };
        }
    }
}

/// A new plain object that carries `data` as an instance of the host's class `class` (a number
/// the host gives its classes); `finalizer` gets `data` when the object is freed.
pub fn object(cx: &mut Cx, class: u32, data: *mut c_void, finalizer: Option<Finalizer>) -> Handle {
    cx.new_object_with(crate::native::Intrinsic::ObjectPrototype, Opaque { class, data, finalizer })
}

/// The pointer of an object made by `object` with this class; null for anything else.
pub fn opaque(v: &Handle, class: u32) -> *mut c_void {
    unsafe { host_data(v.raw()) }
        .and_then(|d| d.downcast_ref::<Opaque>())
        .filter(|o| o.class == class)
        .map_or(core::ptr::null_mut(), |o| o.data)
}

/// The length of an array (its `length`, holes counted); `None` for any other value (a proxy of
/// an array included). No JS runs.
#[inline]
pub fn array_length(v: &Handle) -> Option<u32> {
    v.is_array().then(|| unsafe { (*v.raw().ptr::<crate::object::Array>()).len })
}

/// Element `i` of an array when it is there: below the length and no hole, what `a[i]` reads
/// with no code run (an array's elements are data, never accessors). `None` otherwise (a hole,
/// past the end, no array), where the generic read decides what `a[i]` is.
#[inline]
pub fn array_element(v: &Handle, i: u32) -> Option<Handle> {
    if !v.is_array() {
        return None;
    }
    unsafe {
        let a = v.raw().ptr::<crate::object::Array>();
        if i >= (*a).len {
            return None;
        }
        let x = *(*a).elems.add(i as usize);
        if x == Value::HOLE {
            return None;
        }
        crate::object::incref_if_heap(x);
        Some(Handle::from_raw(x))
    }
}

/// Whether defining an own data property of `o` with the value `v` (CreateDataProperty, of a key
/// that is no object) can run none of the program's code and write no bytes of a buffer: true for
/// a plain object but one of a typed layout given an object (by `Cx::create_data_property`; a
/// typed field converts `v` through its `valueOf`), for a function and an array but a dense one
/// given an object (by `Cx::define_property` with a data descriptor; a dense array's element
/// converts `v` the same way), and for a value that is no object (refused); false for a proxy (JS
/// gives it a `defineProperty` trap), a typed array (an element converts `v`, into its bytes), a
/// typed layout's object and a dense array given an object. No JS runs.
pub fn plain_define(o: &Handle, v: &Handle) -> bool {
    let x = o.raw();
    if !x.is_object() {
        return true;
    }
    match unsafe { (*x.ptr::<Header>()).kind } {
        crate::object::KIND_OBJECT => !v.raw().is_object() || unsafe { (*(*x.ptr::<crate::object::Obj>()).shape).kinds.is_none() },
        crate::object::KIND_ARRAY => !v.is_object() || unsafe { crate::dense::kind(x.ptr()) }.is_none(),
        kind => crate::object::is_function_kind(kind),
    }
}

/// The most properties `object_of` gives a cell of its own; more are defined one by one.
pub const OBJECT_OF_MAX: usize = 64;

/// A new plain object of the current context with these properties, made as an object literal of
/// these names is: one cell, the literal's shape, each value in its slot (`values` gives one per
/// name, which moves in). A name that is an array index ("0") is a key of the shape as any other,
/// as in a literal (the order of keys puts it first). `None`, with `values` untouched, when a name
/// repeats or there are more than `OBJECT_OF_MAX`: the caller then defines the properties one by
/// one. No JS runs.
pub fn object_of(names: &[crate::native::Name], values: impl Iterator<Item = Handle>) -> Option<Handle> {
    let literal = literal(names)?;
    // SAFETY: the shape of the current context, made just now.
    Some(unsafe { object_in(literal, values) })
}

/// The shape `object_of` gives an object of some names in a context, kept by a host that makes
/// many objects of those names (`object_in`): no walk of the shape tree for each. It is the same
/// shape for the same names in the same context, every time.
///
/// It is good in the context that was current when `literal` made it, for as long as that
/// context's shapes are: until a collection reclaims the context (`gc.rs`, "Contexts"), which
/// happens only after the host freed it and nothing of it is left. A host that keeps literals
/// across its calls keys them by the context (the VM never gives a context's number to another).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Literal(*mut crate::shape::Shape);

impl Literal {
    /// How many names it has: the values an object of it takes.
    pub fn len(self) -> usize {
        // SAFETY: a literal's shape lives while it is good (its type's promise to `object_in`);
        // its key list never changes (a tree shape).
        unsafe { (*self.0).keys.len() }
    }

    /// Whether it has no names (`{}`).
    pub fn is_empty(self) -> bool {
        self.len() == 0
    }
}

/// The literal of these names in the current context (`Literal`): `None` when a name repeats or
/// there are more than `OBJECT_OF_MAX`. Grows the shape tree the first time; no JS runs.
pub fn literal(names: &[crate::native::Name]) -> Option<Literal> {
    let n = names.len();
    if n > OBJECT_OF_MAX || (1..n).any(|i| names[..i].contains(&names[i])) {
        return None;
    }
    // SAFETY: a `Name` is its atom (`repr(transparent)`).
    let keys = unsafe { core::slice::from_raw_parts(names.as_ptr() as *const u32, n) };
    Some(Literal(unsafe { rt::object_shape((*rt::rt()).object_proto, keys) }))
}

/// A new plain object of `literal`'s shape, as `object_of` makes one: one cell, each value in its
/// slot (`values` gives one per name, which moves in; a slot it leaves unfilled holds undefined,
/// and what it gives past the names is not taken). No JS runs.
///
/// # Safety
///
/// `literal` is good in the current context (`Literal`).
pub unsafe fn object_in(literal: Literal, values: impl Iterator<Item = Handle>) -> Handle {
    let n = literal.len();
    unsafe {
        use crate::object::{KIND_OBJECT, OBJECT_HEAD, Obj, Object, inline_slots};
        let o = rt::alloc_cell(OBJECT_HEAD + 8 * n) as *mut Object;
        o.write(Object { obj: Obj { hdr: Header { rc: 1, kind: KIND_OBJECT, a: 0, b: 0, c: 0 }, shape: literal.0 }, extra: core::ptr::null_mut() });
        let mut filled = 0;
        for v in values.take(n) {
            *inline_slots(o).add(filled) = v.into_raw();
            filled += 1;
        }
        // A slot the values did not fill holds undefined.
        for i in filled..n {
            *inline_slots(o).add(i) = Value::UNDEFINED;
        }
        Handle::from_raw(Value::object(o as *const Header))
    }
}

/// The shape of a plain object as a number (its address), `None` for any other value: objects of
/// one layout and one prototype have the same one. For tests and diagnostics: what shows that
/// objects made apart share their shape.
pub fn shape_of(v: &Handle) -> Option<usize> {
    let plain = v.is_object() && unsafe { (*v.raw().ptr::<Header>()).kind } == crate::object::KIND_OBJECT;
    plain.then(|| unsafe { (*v.raw().ptr::<crate::object::Obj>()).shape as usize })
}

/// A new array of the handles `items[from..]`, which move into it (the vector keeps `..from`), as
/// an array literal is made: one allocation, the values copied once. `None`, with `items`
/// untouched, when they are more than the longest array has (`MAX_LENGTH`). No JS runs. Panics
/// when `from` is past the end.
pub fn array_take(items: &mut Vec<Handle>, from: usize) -> Option<Handle> {
    let n = items.len().checked_sub(from).expect("an array of the handles past the end");
    if n >= crate::MAX_LENGTH as usize {
        return None;
    }
    unsafe {
        // A handle is its value (`repr(transparent)`): the array takes over their references, and
        // the vector forgets them.
        let a = crate::object::new_array(items.as_ptr().add(from) as *const Value, n);
        items.set_len(from);
        Some(Handle::from_raw(Value::object(a as *const Header)))
    }
}

/// The bytes of a typed array: its element type, where they are, and how many elements. The
/// pointer is good while the array lives (its buffer is never moved or resized).
#[inline]
pub fn typed_array_data(v: &Handle) -> Option<(crate::native::Elem, *mut u8, usize)> {
    unsafe { typedarray::data(v.raw()) }
}

/// `typed_array_data` of a typed array whose element type is `elem` or `also` (`Elem`'s numbers,
/// the same twice for one), its kind and type tested in one compare; `None` for any other value.
#[inline(always)]
pub fn typed_array_of(v: &Handle, elem: u8, also: u8) -> Option<(*mut u8, usize)> {
    unsafe { typedarray::data_of(v.raw(), elem, also) }
}

/// A new typed array of `class` (one of the realm's typed arrays' constructors, of elements
/// `elem`) over a copy of `bytes`, its bytes in its own cell as `new T(n)` makes a small one (one
/// allocation, its `ArrayBuffer` made when the program asks for it): what a host's small result
/// is. `None` when the bytes are no whole number of elements or more than a cell takes
/// (`typedarray::OWN_MAX`): the caller makes a buffer and a view of it. No JS runs.
#[inline]
pub fn typed_array_copy(class: &'static Class, elem: crate::native::Elem, bytes: &[u8]) -> Option<Handle> {
    if !bytes.len().is_multiple_of(elem.size()) {
        return None;
    }
    unsafe {
        // `class` is `elem`'s own: once a typed array of `elem` was made the realm's way, its
        // shape is where compiled code reads it too (`realm::typed_shapes`).
        let known = *crate::realm::typed_shapes_of().add(elem as usize);
        let shape = if known.is_null() { crate::realm::typed_shape(class, elem) } else { known };
        Some(Handle::from_raw(typedarray::new_own_copy(shape, elem, bytes)?))
    }
}

/// The bytes of an ArrayBuffer, good while it lives.
pub fn array_buffer_data(v: &Handle) -> Option<(*mut u8, usize)> {
    unsafe { typedarray::buffer_bytes(v.raw()) }
}

/// All the bytes of the buffer an ArrayBuffer is or a typed array views (not only the view's):
/// what two views of one buffer share, whichever parts of it they cover.
#[inline]
pub fn buffer_extent(v: &Handle) -> Option<(*mut u8, usize)> {
    unsafe { typedarray::extent(v.raw()) }
}

/// A new ArrayBuffer, an instance of `class` (the realm's `ArrayBuffer`), over `len` bytes of the
/// host's at `data`, not copied: JS reads and writes them there. `release` gets `opaque` once,
/// when the buffer is freed (it runs no JS).
///
/// # Safety
///
/// `len` is at most `MAX_BYTES`, and `data` is valid for reads and writes of `len` bytes (any
/// pointer when `len` is 0) until `release` is called; meanwhile nothing else touches them while
/// JS runs or a view of them is lent out (`Cx::with_buffer`, `array_buffer_data`).
pub unsafe fn external_buffer(cx: &mut Cx, class: &'static Class, data: *mut u8, len: usize, release: Finalizer, opaque: *mut c_void) -> Handle {
    let own = cx.class_prototype(class);
    let data = Box::new(unsafe { typedarray::buffer_external(data, len, release, opaque) });
    Handle::from_raw(unsafe { crate::func::host_instance(own.raw(), Value::UNDEFINED, data) })
}

/// Where the native data of a host object is (one `Cx::new_object_with_prototype` made, or a
/// builtin's), to downcast to the type it was made with; `None` for any other value. The data
/// lives as long as the object; whoever reads it through the pointer keeps the object alive and
/// makes no reference that another one (the VM's, while it runs) could overlap.
pub fn data(v: &Handle) -> Option<*mut dyn core::any::Any> {
    unsafe { host_data(v.raw()) }.map(|d| d as *mut dyn core::any::Any)
}

/// A value's text as the VM prints it with no JS run (a primitive's ToString, an object's fixed
/// text): what an uncaught exception shows when its own ToString fails.
pub fn display(v: &Handle) -> String {
    crate::string::convert::display(v.raw())
}

/// The global object.
pub fn global() -> Handle {
    // It is made with the global bindings.
    for v in crate::realm::globals() {
        unsafe { decref_if_heap(v) };
    }
    let v = crate::realm::global_this();
    unsafe { crate::object::incref_if_heap(v) };
    Handle::from_raw(v)
}

/// Releases a word (`from_bits` and a drop): for a host that frees without a VM at hand.
///
/// # Safety
///
/// As `from_bits`.
pub unsafe fn release(bits: u64) {
    unsafe { decref_if_heap(Value(bits)) };
}

/// The context a JS function was made in (`context.rs`, "Calls"): a function, an arrow, a method
/// or a class of a program is its program's; a bound function is its target's. `None` for a
/// native function (a builtin, one of the host's) and every other value. Runs no JS, needs no
/// context entered.
pub fn function_context(f: &Handle) -> Option<u32> {
    context_of(f.raw())
}

/// `function_context` of a value.
pub(crate) fn context_of(mut f: Value) -> Option<u32> {
    use crate::object::{Bound, Closure, KIND_BOUND, KIND_CLOSURE};
    // A bound function of a bound function: a chain the program made, which ends.
    loop {
        if !f.is_object() {
            return None;
        }
        unsafe {
            match (*f.ptr::<Header>()).kind {
                KIND_CLOSURE => {
                    let c = f.ptr::<Closure>();
                    // The host's pseudo-frame closure has no module.
                    return (!(*c).proto.is_null()).then(|| crate::vm::context_of_k((*c).k));
                }
                KIND_BOUND => f = (*f.ptr::<Bound>()).target,
                _ => return None,
            }
        }
    }
}

/// The address of an object's cell (stable while it lives); null for a primitive.
pub fn identity(v: &Handle) -> *const c_void {
    if v.is_object() { v.raw().ptr::<Header>() as *const c_void } else { core::ptr::null() }
}
