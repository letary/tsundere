//! What compiled code needs of the interpreter (the `jit` feature, which `tsundere-jit` turns on):
//! the layout its inline paths read, the steps, and the calls of the VM that are not exits.
//!
//! Compiled code is a fast-forward of the interpreter on the frame the call built (`JitEntry`).
//! What it does not do itself it asks of the VM and goes on, in three ways:
//!
//! - **Steps.** An instruction whose handler works on its own frame (it reads and writes registers
//!   and the heap, runs JS nested, and moves `pc` to the next instruction or a jump target) runs
//!   through that handler: `STEPS[op](pc, base, vm)` returns the index of the instruction the
//!   handler went on to. Compiled code has stored the registers the instruction reads before, and
//!   reloads what it writes after. An exception the instruction raises is not unwound: the
//!   unwinder sees `Vm::jit_step_base` and leaves the state as it is, and the step returns
//!   `JIT_THROW`; compiled code then leaves with the instruction's index and `JIT_THROW`, and the
//!   interpreter unwinds from there. The instructions that push or pop a frame (calls, returns,
//!   an accessor entered as a frame, the generators') are not steps (`steppable`).
//! - **Properties** (`get_prop`, `set_prop`): a property instruction's cached forms as their
//!   handlers read them, the shared cache, else the generic path, where a getter or a setter runs
//!   nested instead of as a frame (a site the interpreter has made `GetPropGetter` is still right
//!   for it).
//! - **Calls** (`call`, `construct`): the callee runs on the window the caller built, as the
//!   interpreter enters it, but returns to `JIT_RET`, a `Halt` that ends the nested run the call
//!   is; compiled code then finds the result in the window's callee slot. A compiled callee is
//!   called at once; one that made its return itself (`JIT_DONE`) leaves only its arguments past
//!   its parameters and the caller's dead registers its frame overlaps to release here
//!   (`calls::release_window`); one that stopped at its `Ret` is finished here (`op_ret`), with no
//!   run of the interpreter. A callee that raises with no handler of its own unwinds up to `JIT_RET`,
//!   where the unwinder stops, and the call reports `CALL_THREW`. When the native stack is low,
//!   a call does nothing and says `CALL_LEAVE`: compiled code leaves to the interpreter at the
//!   call, which makes it without a native frame, so a deep recursion through compiled code
//!   goes on interpreted instead of running out of native stack.
//! - **Direct calls** (`Site`, `fill_site`, `finish_up`): compiled code that enters its callee's
//!   compiled code itself, on a frame above its registers, asks the VM only to record which
//!   callee a site can enter, and to finish a callee whose code left to the interpreter.

use super::{Ctl, St, set};
use crate::object::{Array, Closure, Header, JIT_DONE, JIT_THROW, KIND_ARRAY, KIND_CLOSURE, KIND_NATIVE, Native, Obj, Object, incref_if_heap, inline_slots};
use crate::opcode::{Op, a, b, c};
use crate::rt;
use crate::value::Value;
use crate::vm::{Proto, Ty, Vm};

// ---------------------------------------------------------------------------------------------
// The layout compiled code reads

/// Byte offsets in the cells compiled code reads inline.
pub mod layout {
    use crate::object::{Array, Cell, Closure, Header, Native, OBJECT_HEAD, Obj, Object};
    use core::mem::offset_of;

    /// `Header::rc` (a `u32`), the first field.
    pub const RC: i32 = offset_of!(Header, rc) as i32;
    /// `Header::kind`, and `Header::a` right after it (read together as a `u16`).
    pub const KIND: i32 = offset_of!(Header, kind) as i32;
    pub const HDR_A: i32 = offset_of!(Header, a) as i32;
    pub const SHAPE: i32 = offset_of!(Obj, shape) as i32;
    /// A plain object's first inline slot.
    pub const INLINE: i32 = OBJECT_HEAD as i32;
    /// The overflow array of every kind that has own properties.
    pub const EXTRA: i32 = offset_of!(Object, extra) as i32;
    pub const ARRAY_LEN: i32 = offset_of!(Array, len) as i32;
    /// Right after `ARRAY_LEN` (the two are stored as one word, the length in its low half).
    pub const ARRAY_CAP: i32 = offset_of!(Array, cap) as i32;
    pub const ARRAY_ELEMS: i32 = offset_of!(Array, elems) as i32;
    pub const ARRAY_HOLES: i32 = offset_of!(Array, holes) as i32;
    /// An array's own room for elements (`object.rs`, "Storage" at `Array`), and how many it may
    /// have.
    pub const ARRAY_HEAD: i32 = crate::object::ARRAY_HEAD as i32;
    pub const ARRAY_INLINE_MAX: usize = crate::object::INLINE_MAX;
    /// The largest cell of the size classes (`rt::MAX_SMALL`).
    pub const MAX_SMALL: usize = crate::rt::MAX_SMALL;
    /// A free cell's link to the next one of its size class.
    pub const FREE_NEXT: i32 = 8;
    /// The bits of an object's value are this tag and the cell's address.
    pub const OBJECT_TAG: u64 = crate::value::TAG_OBJECT;
    /// A string's, a symbol's and a BigInt's tag: the top 16 bits of their values.
    pub const STRING_TAG: u64 = crate::value::TAG_STRING >> 48;
    pub const SYMBOL_TAG: u64 = crate::value::TAG_SYMBOL >> 48;
    pub const BIGINT_TAG: u64 = crate::value::TAG_BIGINT >> 48;
    const _: () = assert!(ARRAY_CAP == ARRAY_LEN + 4 && ARRAY_HOLES + 8 == ARRAY_HEAD && cfg!(target_endian = "little"));
    // A closure's `entry` is a function pointer or null (`None`).
    const _: () = assert!(size_of::<Option<crate::object::JitEntry>>() == 8);
    pub const TYPED_DATA: i32 = crate::typedarray::DATA_OFFSET as i32;
    pub const TYPED_LEN: i32 = crate::typedarray::LEN_OFFSET as i32;
    /// A typed array's struct: where its own bytes start in its cell (`typedarray::new_own`), and
    /// its last fields (`offset` right after `len`, so the two are one word; then `buffer`).
    pub const TYPED_HEAD: usize = crate::typedarray::TYPED_HEAD;
    pub const TYPED_BUFFER: i32 = crate::typedarray::BUFFER_OFFSET as i32;
    pub const TYPED_OWN_MAX: usize = crate::typedarray::OWN_MAX;
    const _: () = assert!(TYPED_BUFFER == TYPED_LEN + 8 && TYPED_DATA + 8 == TYPED_LEN && TYPED_HEAD as i32 == TYPED_BUFFER + 8);
    pub const CELL_VALUE: i32 = offset_of!(Cell, value) as i32;
    pub const CLOSURE_K: i32 = offset_of!(Closure, k) as i32;
    /// A closure's first captured cell.
    pub const UPVALUES: i32 = crate::object::CLOSURE_HEAD as i32;
    pub const NATIVE_F: i32 = offset_of!(Native, f) as i32;
    /// What a call of a host function's fast entry reads (`host::FastCall`): a native's `HostFn`
    /// (null for a builtin), the entry (null for none: `Option` of a function pointer) and its
    /// `data`.
    pub const NATIVE_HOST: i32 = offset_of!(Native, host) as i32;
    pub const HOSTFN_FAST: i32 = offset_of!(crate::host::HostFn, fast) as i32;
    pub const HOSTFN_DATA: i32 = offset_of!(crate::host::HostFn, data) as i32;
    const _: () = assert!(size_of::<Option<crate::host::FastCall>>() == 8);
    /// `Vm::new_target`: what `New` hands the constructor's first instruction (`NewTarget`).
    pub const VM_NEW_TARGET: i32 = offset_of!(crate::vm::Vm, new_target) as i32;
    /// What `new` inline reads (`func::new_this`'s fast path): a closure's proto, the proto's
    /// flags and the instance it last made (`Proto::inst_*`), a shape's prototype and its mark.
    pub const CLOSURE_PROTO: i32 = offset_of!(Closure, proto) as i32;
    pub const CLOSURE_CODE: i32 = offset_of!(Closure, code) as i32;
    pub const CLOSURE_DIRECT: i32 = offset_of!(Closure, direct) as i32;
    /// `Header::b` (a closure's register count) and `Header::a` (its parameter count).
    pub const HDR_B: i32 = offset_of!(Header, b) as i32;
    pub const VM_STACK_END: i32 = offset_of!(crate::vm::Vm, stack_end) as i32;
    /// `Vm::native.top`: where an entry into the VM from a native's call puts its frames, which a
    /// raw call of a host function from compiled code sets as a native's call does.
    pub const VM_NATIVE_TOP: i32 = (offset_of!(crate::vm::Vm, native) + offset_of!(crate::vm::NativeCall, top)) as i32;
    pub const PROTO_FLAGS: i32 = offset_of!(crate::vm::Proto, flags) as i32;
    pub const PROTO_INST_SHAPE: i32 = offset_of!(crate::vm::Proto, inst_shape) as i32;
    pub const PROTO_INST_FN_SHAPE: i32 = offset_of!(crate::vm::Proto, inst_fn_shape) as i32;
    pub const PROTO_INST_PROTO_SLOT: i32 = offset_of!(crate::vm::Proto, inst_proto_slot) as i32;
    pub const PROTO_INST_FREE: i32 = offset_of!(crate::vm::Proto, inst_free) as i32;
    pub const PROTO_INST_ZEROS: i32 = offset_of!(crate::vm::Proto, inst_zeros_at) as i32;
    pub const PROTO_INST_NZEROS: i32 = offset_of!(crate::vm::Proto, inst_nzeros) as i32;
    pub const SHAPE_PROTO: i32 = offset_of!(crate::rt::Shape, proto) as i32;
    /// The shape an add came from (`Shape::parent`): `SetPropAdd`'s cached shape is the child.
    pub const SHAPE_PARENT: i32 = offset_of!(crate::rt::Shape, parent) as i32;
    pub const SHAPE_IS_PROTO: i32 = offset_of!(crate::rt::Shape, is_proto) as i32;
}

/// A function's flags `new` reads (`func.rs`).
pub mod flags {
    pub const CTOR: u8 = crate::func::CTOR;
    pub const DERIVED: u8 = crate::func::DERIVED;
    pub const FORWARD: u8 = crate::func::FORWARD;
    pub const NEW_TARGET: u8 = crate::func::NEW_TARGET;
    /// A generator's or an async function's: no direct call enters its code (`direct_entry`).
    pub const GENERATOR: u8 = crate::func::GENERATOR;
    pub const ASYNC: u8 = crate::func::ASYNC;
}

/// The opcodes compiled code reads at a callee's return.
pub mod ops {
    pub const RET: u8 = crate::opcode::Op::Ret as u8;
    pub const RET_UNDEF: u8 = crate::opcode::Op::RetUndef as u8;
}

/// The kinds and bits of the header compiled code tests.
pub mod kinds {
    pub const OBJECT: u8 = crate::object::KIND_OBJECT;
    pub const ARRAY: u8 = crate::object::KIND_ARRAY;
    pub const TYPED: u8 = crate::typedarray::KIND_TYPED;
    pub const NATIVE: u8 = crate::object::KIND_NATIVE;
    pub const CLOSURE: u8 = crate::object::KIND_CLOSURE;
    pub const BOUND: u8 = crate::object::KIND_BOUND;
    /// A proxy: its `hdr.a` is 1 when its target is callable (`object::is_callable`).
    pub const PROXY: u8 = crate::object::KIND_PROXY;
    /// An array's `hdr.a` bits: holes, and the dense kinds.
    pub const HOLEY: u8 = crate::object::HOLEY;
    pub const DENSE_F64: u8 = crate::object::DENSE_F64;
    pub const DENSE_I32: u8 = crate::object::DENSE_I32;
    /// A typed array's `hdr.b`: its bytes are in its own cell (`typedarray::OWN_BYTES`).
    pub const TYPED_OWN_BYTES: u8 = crate::typedarray::OWN_BYTES;
}

/// A typed array's element type (`hdr.a`).
pub use crate::typedarray::Elem;

/// The bytes a cell of `size` takes: its size class's (`rt::cell_room`).
pub fn cell_room(size: usize) -> usize {
    rt::cell_room(size)
}

/// Where the head of the free list of the size class of `size` bytes (1..=`layout::MAX_SMALL`)
/// is: compiled code pops a cell from it as `rt::alloc` does.
pub fn free_list(size: usize) -> *mut *mut u8 {
    rt::free_head(size)
}

/// The counter of cells handed out, in the `stats` build (compiled code counts the cells it takes
/// off a free list, so that the balance holds); `None` in any other.
pub fn alloc_counter() -> Option<*mut u64> {
    cfg!(feature = "stats").then(rt::alloc_counter)
}

/// The first word of a new cell: a count of 1, the kind and the kind's three bytes.
pub fn header_word(kind: u8, a: u8, b: u8, c: u8) -> u64 {
    // SAFETY: `Header` is 8 bytes of plain integers.
    unsafe { core::mem::transmute::<Header, u64>(Header { rc: 1, kind, a, b, c }) }
}

/// Where the shape of every new array is (`Runtime::array_shape`, the realm's).
pub fn array_shape_at() -> *const usize {
    unsafe { (&raw const (*rt::rt()).array_shape) as *const usize }
}

/// The inline slots of an object literal's shape (`NewObj`'s, a word of the code).
///
/// # Safety
///
/// `shape` is the shape a verified `NewObj` names.
pub unsafe fn literal_cap(shape: usize) -> usize {
    unsafe { (*(shape as *const rt::Shape)).inline_cap as usize }
}

/// The module slots of `p`'s module (`GetMod` / `SetMod` read them from the running closure's
/// constants; every closure of a proto has the same).
pub fn module_slots(p: &Proto) -> *mut Value {
    p.frame_k[0].0 as *mut Value
}

/// Where the prototype epoch is (`shape.rs`): `GetPropProto`'s guard compares it.
pub fn proto_epoch() -> *const u32 {
    unsafe { &raw const (*rt::rt()).proto_epoch }
}

// ---------------------------------------------------------------------------------------------
// Typed arrays: the builtins compiled code makes its own calls of

/// The builtins whose calls compiled code makes in a form of its own (`plan::natives`), each known
/// by its `Native::f`, from the realm's tables: a callee whose `f` it is computes that builtin,
/// whatever object holds it and whatever the program did to the globals.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Builtin {
    /// `%TypedArray%.from`.
    TypedFrom,
    /// `%TypedArray%.prototype.set`.
    TypedSet,
    /// `Array.from`.
    ArrayFrom,
}

/// What the lean paths need of the realm, found once per realm: the typed arrays' classes (by
/// element type), their constructors' `Native::f`, `Array`'s and the three builtins'.
struct Known {
    realm: *const crate::native::Realm,
    classes: [Option<&'static crate::native::Class>; Elem::ALL.len()],
    ctors: [usize; Elem::ALL.len()],
    array: usize,
    builtins: [usize; 3],
}

static mut KNOWN: Known = Known { realm: core::ptr::null(), classes: [None; Elem::ALL.len()], ctors: [0; Elem::ALL.len()], array: 0, builtins: [0; 3] };

/// `KNOWN` for the realm of the VM that runs.
fn known() -> &'static Known {
    use crate::native::Global;
    unsafe {
        let realm = crate::realm::realm();
        let k = &raw mut KNOWN;
        if !core::ptr::eq((*k).realm, realm) {
            let class = |name: &str| realm.globals.iter().find_map(|g| match g {
                Global::Class(c) if c.name == name => Some(*c),
                _ => None,
            });
            let typed = realm.globals.iter().find_map(|g| match g {
                Global::Hidden("%TypedArray%", c) => Some(*c),
                _ => None,
            });
            let method = |t: &crate::native::Table, name: &str| t.methods.iter().find(|m| m.0 == name).map_or(0, |m| m.1 as usize);
            let classes = Elem::ALL.map(|e| class(e.name()));
            let array = class("Array");
            *k = Known {
                realm,
                classes,
                ctors: classes.map(|c| c.map_or(0, |c| c.constructor as usize)),
                array: array.map_or(0, |c| c.constructor as usize),
                builtins: [
                    typed.map_or(0, |c| method(c.statics, "from")),
                    typed.map_or(0, |c| method(c.prototype, "set")),
                    array.map_or(0, |c| method(c.statics, "from")),
                ],
            };
        }
        &*k
    }
}

/// The `Native::f` of `b` in the realm, if the realm has it.
pub fn builtin_function(b: Builtin) -> Option<usize> {
    let f = known().builtins[b as usize];
    (f != 0).then_some(f)
}

/// The element type of the typed arrays whose constructor's `Native::f` is `f`, if it is one of the
/// realm's.
pub fn typed_constructor_elem(f: usize) -> Option<Elem> {
    let k = known();
    Elem::ALL.into_iter().find(|e| f != 0 && k.ctors[*e as usize] == f)
}

/// The empty shape of the typed arrays of `elem`, found as the builtins find it
/// (`realm::typed_shape`).
#[inline]
fn typed_shape(elem: Elem) -> Option<*mut rt::Shape> {
    unsafe {
        let s = *crate::realm::typed_shapes().add(elem as usize);
        if !s.is_null() {
            return Some(s);
        }
    }
    known().classes[elem as usize].map(|c| crate::realm::typed_shape(c, elem))
}

/// Where the shape of the typed arrays of `elem` is kept (null until the first was made): what
/// compiled code reads to make one inline.
pub fn typed_shape_at(elem: Elem) -> *const usize {
    unsafe { crate::realm::typed_shapes().add(elem as usize) as *const usize }
}

/// The element type of the typed arrays the native `this` makes, when it is one of the realm's
/// typed arrays' constructors.
unsafe fn constructed(this: Value) -> Option<Elem> {
    unsafe { native_function(this).and_then(typed_constructor_elem) }
}

/// `new T(n)` (`NewSelf` of a typed array's constructor whose `Native::f` compiled code checked,
/// `elem` its element type) for an int32 `n` whose elements fit a cell (`OWN_MAX` bytes): the new
/// array (owned), as the constructor makes it; 0, with nothing done, for anything else (the VM's
/// `new`).
pub unsafe extern "C" fn typed_new(elem: u32, n: u64) -> u64 {
    unsafe {
        let Some(elem) = Elem::ALL.get(elem as usize).copied() else { return 0 };
        let n = Value(n);
        if !n.is_int() || n.as_int() < 0 || n.as_int() as usize > crate::typedarray::OWN_MAX / elem.size() {
            return 0;
        }
        let Some(shape) = typed_shape(elem) else { return 0 };
        crate::typedarray::new_own(shape, elem, n.as_int() as usize).map_or(0, |v| v.0)
    }
}

/// `T.from(source)` with one argument (the callee's `Native::f` compiled code checked to be
/// `%TypedArray%.from`): when `this` is one of the realm's typed arrays' constructors and the
/// source is read at once (`typedarray::from_numbers`: an array or a typed array of numbers whose
/// iteration runs no code), the new typed array (owned), what the builtin makes; 0, with nothing
/// done, for anything else (the call).
pub unsafe extern "C" fn typed_from(this: u64, source: u64) -> u64 {
    unsafe {
        let Some(elem) = constructed(Value(this)) else { return 0 };
        let Some(shape) = typed_shape(elem) else { return 0 };
        crate::typedarray::from_numbers(shape, elem, Value(source), true).map_or(0, |v| v.0)
    }
}

/// `t.set(source)` with one argument (the callee's `Native::f` compiled code checked): when `t` is
/// a typed array and the source an array without holes or a typed array of its content type that
/// fits it (`typedarray::storable`), the elements converted at once (`Cx::set_from`), and 1; 0,
/// with nothing done, for anything else (the call, which raises what it raises).
pub unsafe extern "C" fn typed_set(this: u64, source: u64) -> u32 {
    unsafe {
        let Some(t) = crate::typedarray::as_typed(Value(this)) else { return 0 };
        let Some(src) = crate::typedarray::source_of(Value(source)) else { return 0 };
        if src.len() > (*t).len as usize || !crate::typedarray::storable(crate::typedarray::elem_of(t), src) {
            return 0;
        }
        crate::typedarray::store_source(t, 0, src) as u32
    }
}

/// `Array.from(source)` with one argument (the callee's `Native::f` compiled code checked): when
/// `this` is the realm's `Array` and the source a typed array whose iteration runs no code, the
/// new array of its elements (owned, `typedarray::to_array`); 0, with nothing done, for anything
/// else (the call).
pub unsafe extern "C" fn array_from(this: u64, source: u64) -> u64 {
    unsafe {
        let array = known().array;
        if array == 0 || native_function(Value(this)) != Some(array) {
            return 0;
        }
        crate::typedarray::to_array(Value(source)).map_or(0, |v| v.0)
    }
}

/// The value module slot `slot` of `p`'s module holds now (borrowed): what a `GetMod` of it reads
/// when compiled code is made (`plan::natives` looks at a callee's to know what a call is likely to
/// be; the call tests it again).
pub fn module_slot_value(p: &Proto, slot: usize) -> Value {
    unsafe { *module_slots(p).add(slot) }
}

/// The function of `v`, when it is a closure (the planner's hint of what a call will run).
///
/// # Safety
///
/// `v` is a live value.
pub unsafe fn closure_function(v: Value) -> Option<*const Proto> {
    unsafe { (v.is_object() && (*v.ptr::<Header>()).kind == KIND_CLOSURE).then(|| (*v.ptr::<Closure>()).proto).filter(|p| !p.is_null()) }
}

/// The `Native::f` of `v`, when it is a native function.
///
/// # Safety
///
/// `v` is a live value.
pub unsafe fn native_function(v: Value) -> Option<usize> {
    unsafe { (v.is_object() && (*v.ptr::<Header>()).kind == KIND_NATIVE).then(|| (*v.ptr::<Native>()).f as usize) }
}

/// The function of the realm's `Math` table under `name`, as a native's `Native::f` holds it (what
/// compiled code compares a callee's with): a native whose `f` it is computes that function,
/// whatever object holds it and whatever the program did to `Math`.
pub fn math_function(name: &str) -> Option<usize> {
    crate::realm::realm().globals.iter().find_map(|g| match g {
        crate::native::Global::Object("Math", t) => t.methods.iter().find(|m| m.0 == name).map(|m| m.1 as usize),
        _ => None,
    })
}

// ---------------------------------------------------------------------------------------------
// Steps

/// A step: runs the instruction at `pc` of the frame at `base` through its handler and returns
/// the index of the instruction it went on to, or `JIT_THROW` when it raised (the exception is
/// pending, nothing was written, see the module comment).
pub type StepFn = unsafe extern "C" fn(pc: *const u32, base: *mut Value, vm: *mut Vm) -> u32;

/// Whether `op`'s handler stays on its frame: no call, return, accessor frame, generator's work or
/// unwinding of its own (a `Throw`). Every other instruction is a step compiled code may take.
pub const fn steppable(op: Op) -> bool {
    use Op::*;
    !matches!(
        op,
        Halt | Call
            | CallM
            | CallT
            | CallSpread
            | Ret
            | RetUndef
            | GetProp
            | GetPropOwn
            | GetPropProto
            | GetPropExtra
            | GetArrLen
            | SetProp
            | SetPropOwn
            | SetPropExtra
            | SetPropAdd
            | GetPropGetter
            | SetPropSetter
            | GetPropPoly
            | SetPropPoly
            | SetPropNum
            | GenStart
            | AsyncStart
            | Yield
            | Resume
            | ResumeRaw
            | Delegate
            | AsyncDelegate
            | AsyncDelegateStep
            | AsyncIterInit
            | AsyncIterNext
            | AsyncIterStep
            | AsyncIterClose
            | IterCheck
            | GetterEnd
            | SetterEnd
            | Throw
            | New
            | NewSelf
            | NewSpread
            | DerivedRet
    )
}

/// One step through the handler `f`.
#[inline(always)]
unsafe fn step(pc: *const u32, base: *mut Value, vm: *mut Vm, f: impl FnOnce(&mut St, u32) -> Ctl) -> u32 {
    unsafe {
        let cl = (*base.sub(3)).ptr::<Closure>();
        let mut s = St { pc, base, k: (*cl).k, vm };
        let saved = core::mem::replace(&mut (*vm).jit_step_base, base);
        let _ = f(&mut s, *pc);
        let threw = (*vm).jit_step_base.is_null();
        (*vm).jit_step_base = saved;
        if threw { JIT_THROW } else { s.pc.offset_from((*cl).code) as u32 }
    }
}

macro_rules! steps {
    ($($name:ident($len:literal, $form:expr) => $($path:ident)::+,)*) => {
        $(
            #[allow(non_snake_case)]
            unsafe extern "C" fn $name(pc: *const u32, base: *mut Value, vm: *mut Vm) -> u32 {
                unsafe { step(pc, base, vm, |s, i| super::$($path)::+(s, i)) }
            }
        )*

        /// The step of each opcode that is `steppable`.
        pub static STEPS: [Option<StepFn>; 256] = {
            let mut t: [Option<StepFn>; 256] = [None; 256];
            $( if steppable(Op::$name) { t[Op::$name as usize] = Some($name as StepFn); } )*
            t
        };
    };
}

for_each_op!(steps);

// ---------------------------------------------------------------------------------------------
// Properties

/// `GetProp*` at `pc` on `x` (borrowed): the value (owned), `EXCEPTION`, or `LEAVE`. The site's own cached
/// forms, the shared cache, else the generic path (`get_prop_slow`, which caches as it goes and
/// runs a getter nested). A getter the site or the shared cache holds (`GetPropGetter`,
/// `poly::GET_GETTER`) is entered as a call is (`accessor`), with no lookup.
pub unsafe extern "C" fn get_prop(vm: *mut Vm, base: *mut Value, pc: *mut u32, x: u64) -> u64 {
    unsafe {
        let x = Value(x);
        if x.is_object() {
            let op = (*pc & 0xff) as u8;
            let o = x.ptr::<Obj>();
            let hit = (*o).shape == super::props::cached_shape(pc.add(2));
            let v = if hit && op == Op::GetPropOwn as u8 {
                Some(*inline_slots(o as *mut Object).add(c(*pc)))
            } else if hit && op == Op::GetPropExtra as u8 {
                Some(*(*(o as *mut Object)).extra.add(c(*pc)))
            } else if hit && op == Op::GetPropProto as u8 && *pc.add(super::props::EPOCH_GET) == (*rt::rt()).proto_epoch {
                Some(*super::props::cached_slot(pc))
            } else if hit && op == Op::GetPropGetter as u8 && *pc.add(super::props::EPOCH_GET) == (*rt::rt()).proto_epoch {
                let get = (*(*super::props::cached_slot(pc)).ptr::<crate::object::Accessor>()).get;
                if super::accessors::enterable(get, 0) {
                    return accessor(vm, base, get, x, None);
                }
                None
            } else if op == Op::GetArrLen as u8 && (*o).hdr.kind == KIND_ARRAY {
                return Value::int((*(o as *mut Array)).len as i32).0;
            } else if op == Op::GetPropPoly as u8 {
                match super::poly::get_slot(x, *pc.add(1)) {
                    Some(Ok(v)) => return v.0,
                    Some(Err(get)) => return accessor(vm, base, get, x, None),
                    None => None,
                }
            } else {
                None
            };
            if let Some(v) = v {
                incref_if_heap(v);
                return v.0;
            }
        }
        // The generic path runs an inherited getter nested, where the interpreter enters it as a
        // frame: when the native stack is low, the interpreter does it.
        if native_stack_low() {
            return LEAVE;
        }
        super::props::get_prop_slow(vm, base, pc, x).0
    }
}

/// `GetGlobal A C` at `pc` of the frame at `base` (`base::op_getglobal`): the global's value
/// (owned), or `EXCEPTION` (the ReferenceError of a name not defined, or what a getter on the
/// global object raised), as the handler computes it. Compiled code calls it where a step would
/// build the interpreter's state around the handler and write R[A] for compiled code to read back.
pub unsafe extern "C" fn get_global(vm: *mut Vm, base: *mut Value, pc: *const u32) -> u64 {
    unsafe {
        let cl = (*base.sub(3)).ptr::<Closure>();
        super::base::get_global(vm, base, (*cl).k, *pc.add(1), c(*pc) != 0).0
    }
}

/// What `get_prop` and `set_prop` return when they did nothing because the native stack is low:
/// compiled code leaves to the interpreter at the instruction (see `call`). A pattern of the special
/// tag no value has.
pub const LEAVE: u64 = Value::EXCEPTION.bits() + 2;

/// `SetProp*` at `pc`: `x.name = v` (both borrowed): `UNDEFINED`, `EXCEPTION`, or `LEAVE`. The site's own
/// cached forms, the shared cache, else the generic path (a setter runs nested). A setter the site
/// or the shared cache holds (`SetPropSetter`, `poly::SET_SETTER`) is entered as a call is
/// (`accessor`), with no lookup.
pub unsafe extern "C" fn set_prop(vm: *mut Vm, base: *mut Value, pc: *mut u32, x: u64, v: u64) -> u64 {
    unsafe {
        let (x, v) = (Value(x), Value(v));
        if x.is_object() {
            let op = (*pc & 0xff) as u8;
            let o = x.ptr::<Object>();
            let shape = (*o).obj.shape;
            let cached = super::props::cached_shape(pc.add(2));
            if shape == cached && op == Op::SetPropOwn as u8 {
                incref_if_heap(v);
                set(inline_slots(o).add(c(*pc)), v);
                return Value::UNDEFINED.0;
            }
            if shape == cached && op == Op::SetPropExtra as u8 {
                incref_if_heap(v);
                set((*o).extra.add(c(*pc)), v);
                return Value::UNDEFINED.0;
            }
            if shape == cached && op == Op::SetPropNum as u8 {
                let kind = if *pc.add(super::props::EPOCH_SET) == 0 { Ty::F64 } else { Ty::I32 };
                if let Some(n) = crate::structs::value_of_kind(kind, v) {
                    *inline_slots(o).add(c(*pc)) = n;
                    return Value::UNDEFINED.0;
                }
            }
            if op == Op::SetPropAdd as u8
                && shape == (*cached).parent as *const rt::Shape
                && *pc.add(super::props::EPOCH_SET) == (*rt::rt()).proto_epoch
            {
                incref_if_heap(v);
                *inline_slots(o).add(c(*pc)) = v;
                (*o).obj.shape = cached;
                return Value::UNDEFINED.0;
            }
            if shape == cached && op == Op::SetPropSetter as u8 && *pc.add(super::props::EPOCH_SET) == (*rt::rt()).proto_epoch {
                let setter = (*(*super::props::cached_slot(pc)).ptr::<crate::object::Accessor>()).set;
                if super::accessors::enterable(setter, 1) {
                    return setter_result(accessor(vm, base, setter, x, Some(v)));
                }
            }
            if op == Op::SetPropPoly as u8 {
                match super::poly::set_slot(x, *pc.add(1), v) {
                    Some(Ok(())) => return Value::UNDEFINED.0,
                    Some(Err(setter)) => return setter_result(accessor(vm, base, setter, x, Some(v))),
                    None => {}
                }
            }
        }
        if native_stack_low() {
            return LEAVE;
        }
        super::props::set_prop_slow(vm, base, pc, x, v).0
    }
}

/// An inherited getter or setter `f` (a closure `accessors::enterable` with its arguments) that a
/// property instruction of compiled code meets, entered as `call` enters a callee: on a frame
/// above the registers of the frame at `base` (as the interpreter's accessor frame is, but with
/// no slot for the instruction: it returns to `JIT_RET`), its compiled code called at once or the
/// interpreter run nested on it, with `this` and at most one argument (both borrowed). What it
/// returns (owned), `EXCEPTION` (pending; its frame is gone, as after a call), or `LEAVE` when the
/// native stack is low (nothing done: the interpreter enters it as a frame). The generic path it
/// stands for found the accessor by a lookup and called it through a native's nested call.
#[inline(never)]
unsafe fn accessor(vm: *mut Vm, base: *mut Value, f: Value, this: Value, arg: Option<Value>) -> u64 {
    unsafe {
        if native_stack_low() {
            return LEAVE;
        }
        let fp = base.add((*(*base.sub(3)).ptr::<Closure>()).obj.hdr.b as usize);
        // The whole frame (the callee, the links, its registers, which cover `this` and the
        // argument), tested before anything is written above this frame's registers, as the
        // interpreter's accessor frame tests it: `enter` tests the same, but what is written by then
        // would be left with its counts.
        let nregs = (*f.ptr::<Closure>()).obj.hdr.b as usize;
        if fp as usize + (3 + nregs) * size_of::<Value>() > (*vm).stack_end as usize {
            super::calls::stack_overflow(vm);
            return Value::EXCEPTION.0;
        }
        crate::object::incref(f);
        set(fp, f);
        incref_if_heap(this);
        set(fp.add(3), this);
        let nargs = match arg {
            Some(v) => {
                incref_if_heap(v);
                set(fp.add(4), v);
                1
            }
            None => 0,
        };
        if enter(vm, base, fp, nargs) == CALL_THREW {
            return Value::EXCEPTION.0;
        }
        // The result is in the callee slot, which the callee's return left holding nothing else.
        let r = *fp;
        *fp = Value::UNDEFINED;
        r.0
    }
}

/// What `set_prop` answers for a setter `accessor` called: its result dropped.
#[inline(always)]
unsafe fn setter_result(r: u64) -> u64 {
    unsafe {
        if r == Value::EXCEPTION.0 || r == LEAVE {
            return r;
        }
        crate::object::decref_if_heap(Value(r));
        Value::UNDEFINED.0
    }
}

// ---------------------------------------------------------------------------------------------
// Calls

/// What `call` and `construct` report.
pub const CALL_DONE: u32 = 0;
pub const CALL_THREW: u32 = 1;
pub const CALL_LEAVE: u32 = 2;

/// The native stack a call from compiled code leaves above the VM's budget: past it, compiled code
/// leaves its calls to the interpreter (`CALL_LEAVE`), whose own nested runs then still have this
/// much before JS's stack-overflow RangeError.
const NATIVE_RESERVE: usize = 64 << 10;

#[inline(always)]
fn native_stack_low() -> bool {
    rt::stack_position() < unsafe { (*rt::rt()).stack_limit } + NATIVE_RESERVE
}

/// `Call A B` / `CallM A B` / `CallT A Bx` at `pc` (or the `CallH` the interpreter made of a `Call`
/// or a `CallM`), the window at R[A] stored by compiled code (but `CallT`'s callee, which this
/// reads from its slot): the result lands in R[A] (`CALL_DONE`), or the exception is pending
/// (`CALL_THREW`), or nothing happened (`CALL_LEAVE`).
pub unsafe extern "C" fn call(vm: *mut Vm, base: *mut Value, pc: *const u32) -> u32 {
    unsafe {
        if native_stack_low() {
            return CALL_LEAVE;
        }
        let i = *pc;
        let fp = base.add(a(i));
        let op = (i & 0xff) as u8;
        let nargs = if op == Op::CallT as u8 {
            let cl = (*base.sub(3)).ptr::<Closure>();
            super::calls::callt_window((*cl).k, fp, i)
        } else {
            // A `Call`, or the `CallH` the interpreter made of one (`opcode::generic`).
            if op == Op::Call as u8 || (op == Op::CallH as u8 && c(i) as u32 & super::CALLH_M == 0) {
                set(fp.add(3), Value::UNDEFINED);
            }
            b(i)
        };
        let f = *fp;
        if !f.is_object() {
            super::calls::not_callable(vm, f);
            return CALL_THREW;
        }
        let h = f.ptr::<Header>();
        let r = match (*h).kind {
            KIND_CLOSURE => return enter(vm, base, fp, nargs),
            KIND_NATIVE => super::natives::call_native(vm, (*(h as *const Native)).f, fp.add(3), nargs),
            _ => super::calls::call_other(vm, fp, nargs),
        };
        if r == Value::EXCEPTION {
            return CALL_THREW;
        }
        set(fp, r);
        CALL_DONE
    }
}

/// What compiled code calls before a host function's fast entry it calls itself (`codegen.rs`,
/// "Calls of host functions"), in the builds that count or stress (`profile`, `stats`): what
/// `call_native` and the interpreter's `CallH` do first. `None` in any other build.
pub fn native_hook() -> Option<unsafe extern "C" fn(*mut Vm)> {
    #[cfg(any(feature = "profile", feature = "stats"))]
    {
        unsafe extern "C" fn hook(vm: *mut Vm) {
            let _ = vm;
            #[cfg(feature = "profile")]
            crate::profile::count(&crate::profile::NATIVE);
            #[cfg(feature = "stats")]
            unsafe {
                crate::gc::stress(vm)
            };
        }
        Some(hook)
    }
    #[cfg(not(any(feature = "profile", feature = "stats")))]
    None
}

/// `New A B C` / `NewSelf A B C` at `pc`: as `call`, the result in R[A] (and the object made for a
/// JS constructor in R[C], for the `NewEnd` after it).
pub unsafe extern "C" fn construct(vm: *mut Vm, base: *mut Value, pc: *const u32) -> u32 {
    unsafe {
        if native_stack_low() {
            return CALL_LEAVE;
        }
        let i = *pc;
        let fp = base.add(a(i));
        if (i & 0xff) as u8 == Op::NewSelf as u8 {
            let f = *fp;
            incref_if_heap(f);
            set(fp.add(3), f);
        }
        let r = super::calls::construct(vm, fp, b(i), base.add(c(i)));
        if r == Value::EXCEPTION {
            return CALL_THREW;
        }
        if r == super::calls::ENTER {
            return enter(vm, base, fp, b(i));
        }
        set(fp, r);
        CALL_DONE
    }
}

/// `New A B C` / `NewSelf` at `pc` after compiled code made the instance itself (`Proto::inst_*`):
/// R[C] and `this` (R[A+3]) hold it, `Vm::new_target` holds the new target when the constructor
/// takes it: the constructor in R[A] is entered as `construct` would, the result as `construct`'s.
/// `CALL_LEAVE` when the native stack is low (nothing was entered: the interpreter's `New` makes
/// the instance again, and what compiled code made is released by its stores).
pub unsafe extern "C" fn enter_new(vm: *mut Vm, base: *mut Value, pc: *const u32) -> u32 {
    unsafe {
        if native_stack_low() {
            return CALL_LEAVE;
        }
        let i = *pc;
        enter(vm, base, base.add(a(i)), b(i))
    }
}

/// Enters the closure in the window at `fp` (of the frame at `base`) as `calls::enter` does, with
/// `JIT_RET` as its return address, and runs it to its end.
unsafe fn enter(vm: *mut Vm, base: *mut Value, fp: *mut Value, nargs: usize) -> u32 {
    unsafe {
        #[cfg(feature = "profile")]
        {
            crate::profile::count(&crate::profile::JS);
            crate::profile::count(&crate::profile::COMPILED);
        }
        let cl = (*fp).ptr::<Closure>();
        let nb = fp.add(3);
        let nparams = (*cl).obj.hdr.a as usize;
        let nregs = (*cl).obj.hdr.b as usize;
        if nb as usize + nregs * size_of::<Value>() > (*vm).stack_end as usize {
            super::calls::stack_overflow(vm);
            return CALL_THREW;
        }
        if nargs < nparams {
            super::calls::fill_missing(cl, nb.add(1), nargs, nparams);
        }
        set(fp.add(1), Value::raw_ptr(&raw const super::base::JIT_RET[0]));
        set(fp.add(2), Value::raw_ptr(base));
        if (*cl).direct.is_none() {
            callee_compile(cl as *mut Closure, nargs);
        }
        if let Some(entry) = (*cl).direct {
            let r = entry(nb, vm);
            // It returned itself: the rest of the window, and the slot's count on the callee, are
            // the caller's to release.
            if r & JIT_DONE != 0 && r != crate::object::JIT_LEAVE {
                super::calls::release_window_inline(nb, nparams, nregs, nargs, base);
                crate::object::decref(Value::object(cl as *const Header));
                return CALL_DONE;
            }
            return entered(vm, fp, r);
        }
        run_nested(St { pc: (*cl).code, base: nb, k: (*cl).k, vm })
    }
}

/// The interpreter on the callee's frame `s` until it returns to `JIT_RET`.
#[inline(always)]
unsafe fn run_nested(s: St) -> u32 {
    unsafe {
        let vm = s.vm;
        (*vm).nesting += 1;
        let r = super::run(s);
        (*vm).nesting -= 1;
        if r == Value::EXCEPTION.0 { CALL_THREW } else { CALL_DONE }
    }
}

/// The rest of a call whose callee (the closure in the window at `fp`) ran compiled code that
/// returned `r` (`JitEntry`): its return when the code got there, else the interpreter from the
/// instruction it left at, or the unwinding of what it raised.
#[inline(always)]
unsafe fn entered(vm: *mut Vm, fp: *mut Value, r: u32) -> u32 {
    unsafe {
        // Nothing done: the interpreter runs the frame from its first instruction.
        let r = if r == crate::object::JIT_LEAVE { 0 } else { r };
        let cl = (*fp).ptr::<Closure>();
        let mut s = St { pc: (*cl).code.add((r & !JIT_THROW) as usize), base: fp.add(3), k: (*cl).k, vm };
        if r & JIT_THROW != 0 {
            s = super::throw::unwind(s);
        } else {
            // Compiled code that got to its return: the return is done here.
            let w = *s.pc;
            if (w & 0xff) as u8 == Op::Ret as u8 {
                let _ = super::calls::op_ret(&mut s, w);
                return CALL_DONE;
            }
            if (w & 0xff) as u8 == Op::RetUndef as u8 {
                let _ = super::calls::op_retundef(&mut s, w);
                return CALL_DONE;
            }
        }
        run_nested(s)
    }
}

/// `NewStruct` at `pc` (`calls::new_struct`), the window at R[A] and R[C] stored by compiled code:
/// 1 when it made the instance into R[C] (what the fields took moved out of the window), 0 when it
/// missed (nothing changed). Runs no code of the program.
pub unsafe extern "C" fn new_struct(base: *mut Value, pc: *const u32) -> u32 {
    unsafe {
        let cl = (*base.sub(3)).ptr::<Closure>();
        let i = *pc;
        super::calls::new_struct((*cl).k, base.add(a(i)), pc, base.add(c(i))) as u32
    }
}

/// What a struct's field of `kind` starts as (`structs::zero`): the bits compiled code stores into
/// a new instance's slot that `NewStruct` gives no argument.
pub fn field_zero(kind: Ty) -> u64 {
    crate::structs::zero(kind).0
}

/// The function `f` of the module of `p` (`NewStruct`'s constructor): compiled code compares a
/// closure's proto with it.
pub fn module_proto(p: &Proto, f: usize) -> *const Proto {
    unsafe { (p.frame_k[1].0 as *const Proto).add(f) }
}

/// A call compiled code made itself (the window at R[A] of the instruction at `pc`, its callee
/// entered at its compiled code, which returned `r`) that did not end at a return compiled code
/// can do: finished as `call` would have (`entered`).
pub unsafe extern "C" fn finish(vm: *mut Vm, base: *mut Value, pc: *const u32, r: u32) -> u32 {
    unsafe { entered(vm, base.add(a(*pc)), r) }
}

// ---------------------------------------------------------------------------------------------
// Direct calls: compiled code entering a compiled callee itself

/// A call site of compiled code that may enter its callee's compiled code itself (codegen.rs,
/// "Calls"): its cache (the entry of the callee it last entered directly, which the next call
/// compares its callee's with), and its arguments. Lives as long as the code.
#[repr(C)]
pub struct Site {
    pub seen: usize,
    pub nargs: usize,
}

/// `Site::seen` before the site's first call: no entry's address (code is aligned), not 0, which
/// a closure without compiled code has, and not below `SITE_OFF`.
pub const SITE_EMPTY: usize = 9;
/// `Site::seen` once the site's first callee was one no direct call enters (a native function, a
/// function without compiled code, one whose parameters are not the call's arguments), or for a
/// site whose callee is known: the site goes to the VM, or to a host function's fast entry
/// (`codegen.rs`, `host_call`), without looking at its callee for an entry again.
pub const SITE_NEVER: usize = 3;
/// `Site::seen` of a `SITE_NEVER` site whose callee then was no host function with a fast entry
/// (a builtin, a host function of no `host::FastCall`, a JS function): it goes to the VM's call
/// with no look at its callee at all.
pub const SITE_VM: usize = 7;
/// What the direct guard compares `Site::seen` with: below it are `SITE_NEVER` and `SITE_VM`,
/// and no entry's address or `SITE_EMPTY`.
pub const SITE_OFF: usize = 8;
/// `Site::seen` of a site that entered the compiled code of one function directly and then met a
/// closure of another that a direct call may enter: compiled code then tests each callee as
/// `direct_entry` does (a closure with an entry, its parameters the call's arguments, no generator
/// or async function) and enters what passes, instead of comparing it with one entry. A
/// polymorphic site (a method of several classes) so stays in compiled code; before, each change
/// of callee refilled the site and went through the VM.
pub const SITE_POLY: usize = 11;
const _: () = assert!(
    SITE_NEVER < SITE_OFF && SITE_VM < SITE_OFF && SITE_EMPTY >= SITE_OFF && SITE_EMPTY % 2 == 1 && SITE_POLY >= SITE_OFF && SITE_POLY % 2 == 1 && SITE_POLY != SITE_EMPTY
);

/// The cache of `site` (`Site`) after its guard missed on the callee `f`: `f`'s entry when a direct
/// call can enter it and the site entered none yet (`direct_entry`), `SITE_POLY` when it entered
/// another one, `SITE_NEVER` when the site's first callee is one it cannot (a site that entered one
/// directly keeps it). A closure of a function the JIT has not compiled yet (`lazy_entry`) leaves
/// the site as it is: its calls count toward its compile, and the site records its code then. The
/// call goes through the VM (`call`).
///
/// # Safety
///
/// `site` is a compiled call's; `f` a live value.
pub unsafe extern "C" fn fill_site(site: *mut Site, f: u64) {
    unsafe {
        match direct_entry(Value(f), (*site).nargs) {
            Some(e) if (*site).seen == SITE_EMPTY => (*site).seen = e,
            Some(e) if (*site).seen != e && (*site).seen >= SITE_OFF => (*site).seen = SITE_POLY,
            Some(_) => {}
            None if (*site).seen == SITE_EMPTY && !waiting(Value(f)) && !callee_pending(Value(f), (*site).nargs) => (*site).seen = SITE_NEVER,
            None => {}
        }
    }
}

/// Whether `f`, called with `nargs` arguments from compiled code, is a closure without code of a
/// function the JIT left interpreted that `JIT_COMPILE_CALLEE` may still compile: one a direct call
/// could enter (its parameters the arguments, no rest parameter, no generator or async function).
/// The VM's call counts it (`callee_compile`), and a site that met it stays as it is.
unsafe fn callee_pending(f: Value, nargs: usize) -> bool {
    unsafe {
        if !f.is_object() || (*f.ptr::<Header>()).kind != KIND_CLOSURE {
            return false;
        }
        let cl = f.ptr::<Closure>();
        let p = (*cl).proto;
        !p.is_null() && (*cl).direct.is_none() && (*p).jit_tried && !(*p).jit_callee_tried && callee_direct(&*p) && (*cl).obj.hdr.a as usize == nargs
    }
}

/// The closure `cl`, which has no code a compiled caller enters (`Closure::direct`), entered with
/// `nargs` arguments by a call compiled code makes through the VM (`enter`: a call, an accessor): a
/// function the JIT left interpreted (no typed code, or too little) is counted, and at
/// `JIT_CALLEE_CALLS` the JIT is asked to compile it for its compiled callers
/// (`JIT_COMPILE_CALLEE`: a small function, whatever its instructions). The closure, and any other
/// of the function met later, takes the code as its `direct`; a call site then enters it itself
/// (`direct_entry`). The interpreter's calls read `Closure::entry`, which stays empty: interpreted,
/// such a function runs as fast, without the cost of entering and leaving compiled code (`(v) =>
/// v.x ?? v[0]` from an interpreted loop: 18.2 ns interpreted, 19.8 through its compiled code).
#[cold]
unsafe fn callee_compile(cl: *mut Closure, nargs: usize) {
    unsafe {
        let p = (*cl).proto as *mut Proto;
        if p.is_null() || !(*p).jit_tried {
            return;
        }
        if (*p).jit_callee_tried {
            (*cl).direct = (*p).jit_callee;
            return;
        }
        let compile = crate::vm::JIT_COMPILE_CALLEE;
        let (true, Some(compile)) = ((*p).jit_entry.is_none() && callee_direct(&*p) && (*cl).obj.hdr.a as usize == nargs, compile) else { return };
        (*p).jit_calls = (*p).jit_calls.saturating_add(1);
        if (*p).jit_calls < crate::vm::JIT_CALLEE_CALLS {
            return;
        }
        (*p).jit_callee_tried = true;
        (*p).jit_callee = compile(p);
        (*cl).direct = (*p).jit_callee;
    }
}

/// Whether compiled code's calls of `p`, which the JIT left interpreted, enter code compiled for
/// them, or may still get it compiled (`callee_compile`): the planner does not count such a call
/// as a nested run of the interpreter.
pub fn callee_direct(p: &Proto) -> bool {
    // SAFETY: written once, before any VM runs.
    let hook = unsafe { crate::vm::JIT_COMPILE_CALLEE };
    let plain = !p.rest && p.flags & (crate::func::GENERATOR | crate::func::ASYNC) == 0;
    hook.is_some() && plain && (!p.jit_callee_tried || p.jit_callee.is_some())
}

/// Whether `f` is a closure whose function the JIT waits to compile (`lazy_entry`).
unsafe fn waiting(f: Value) -> bool {
    unsafe {
        f.is_object()
            && (*f.ptr::<Header>()).kind == KIND_CLOSURE
            && (*f.ptr::<Closure>()).entry.map(|e| e as usize) == Some(lazy_entry as *const () as usize)
            && !(*(*f.ptr::<Closure>()).proto).jit_tried
    }
}

/// The compiled code of a closure whose function the JIT waits to compile (`Proto::jit_wait`): it
/// counts the call, and at the count the JIT waits for compiles the function (`JIT_COMPILE`); then
/// the closure takes the function's code (none: the JIT refused it), which runs this call. Before
/// that it does nothing (`JIT_LEAVE`): the interpreter runs the frame. Any call that enters a
/// closure's code may enter this one, a direct call of compiled code too: a frame built for the
/// function's code is one for this. (`direct_entry` gives no direct call this entry: a direct call
/// that met `JIT_LEAVE` would leave its caller's compiled code.)
///
/// # Safety
///
/// As any `JitEntry`: the frame at `base` was built for a closure of a function of a loaded module.
pub unsafe extern "C" fn lazy_entry(base: *mut Value, vm: *mut Vm) -> u32 {
    unsafe {
        let cl = (*base.sub(3)).ptr::<Closure>();
        let p = (*cl).proto as *mut Proto;
        if !(*p).jit_tried {
            (*p).jit_calls = (*p).jit_calls.saturating_add(1);
            if (*p).jit_calls < (*p).jit_wait {
                return crate::object::JIT_LEAVE;
            }
            (*p).jit_tried = true;
            let compile = crate::vm::JIT_COMPILE;
            (*p).jit_entry = compile.and_then(|c| c(p));
        }
        (*cl).entry = (*p).jit_entry;
        (*cl).direct = (*p).jit_entry;
        match (*p).jit_entry {
            Some(e) => e(base, vm),
            None => crate::object::JIT_LEAVE,
        }
    }
}

/// The entry a direct call of `f` with `nargs` arguments enters: `f`'s compiled code when `f` is a
/// closure of a function that takes exactly `nargs` parameters (none to fill, none to gather, no
/// argument past them to release) and makes its returns itself (not a generator or an async
/// function); `None` for anything else, which the VM's call makes.
///
/// # Safety
///
/// `f` is a live value.
pub unsafe fn direct_entry(f: Value, nargs: usize) -> Option<usize> {
    unsafe {
        if !f.is_object() || (*f.ptr::<Header>()).kind != KIND_CLOSURE {
            return None;
        }
        let cl = f.ptr::<Closure>();
        let p = (*cl).proto;
        // A closure made before its function was compiled for its callers (`callee_compile`).
        if (*cl).direct.is_none() && !p.is_null() {
            (*cl).direct = (*p).jit_callee;
        }
        let mut entry = (*cl).direct?;
        // A closure made while the JIT waited: the function's code once it has some.
        if entry as usize == lazy_entry as *const () as usize {
            if !(*p).jit_tried {
                return None;
            }
            (*cl).entry = (*p).jit_entry;
            (*cl).direct = (*p).jit_entry;
            entry = (*p).jit_entry?;
        }
        let plain = !p.is_null() && !(*p).rest && (*p).flags & (crate::func::GENERATOR | crate::func::ASYNC) == 0;
        (plain && (*cl).obj.hdr.a as usize == nargs).then_some(entry as usize)
    }
}

/// The address of `lazy_entry`, which a polymorphic direct call site does not enter
/// (codegen.rs, `direct`).
pub fn lazy_entry_at() -> usize {
    lazy_entry as *const () as usize
}

/// A direct call's callee (codegen.rs, "Direct calls"), whose frame compiled code built above its
/// own registers at `up` (the callee slot holding the callee without a count of its own, the links
/// not written), did not make its return itself: its code returned `r`, an instruction to go on
/// at or one that raised. The frame becomes one the interpreter can run and unwind (the links: it
/// returns to `JIT_RET`; the slot's count, which its return or the unwinder gives back) and the
/// call is finished as `call` finishes one (`entered`): the result in the slot at `up`
/// (`CALL_DONE`), or the exception pending (`CALL_THREW`).
pub unsafe extern "C" fn finish_up(vm: *mut Vm, base: *mut Value, up: *mut Value, r: u32) -> u32 {
    unsafe {
        incref_if_heap(*up);
        // The links, which the direct call did not write: a dead register of an interpreted frame
        // further out may lie there (`clear_slots`), released as `set` releases what it replaces.
        set(up.add(1), Value::raw_ptr(&raw const super::base::JIT_RET[0]));
        set(up.add(2), Value::raw_ptr(base));
        entered(vm, up, r)
    }
}

/// The counters of the `profile` feature a call of JS by compiled code adds one to (`profile.rs`:
/// JS calls, and those made by compiled code); `None` in any other build.
pub fn profile_counters() -> Option<[*mut u64; 2]> {
    #[cfg(feature = "profile")]
    {
        Some([crate::profile::JS.as_ptr(), crate::profile::COMPILED.as_ptr()])
    }
    #[cfg(not(feature = "profile"))]
    None
}

/// The function `f` of `p`'s module is a typed function, which a module slot of type `Fn(f)`
/// holds: the slot `slot` of `p`'s module, when it is one (`SlotTy::Fn`). The verifier proves that
/// such a slot holds a closure of `f` or undefined, so a call through it calls `f`.
pub fn slot_function(p: &Proto, slot: usize) -> Option<*mut Proto> {
    match p.slot_type(slot)? {
        crate::vm::SlotTy::Fn(f) => Some(module_proto(p, f as usize) as *mut Proto),
        _ => None,
    }
}

/// A host function compiled code calls itself, read from its `HostFn` when the caller is compiled:
/// its fast entry (`host::FastCall`), its data, and its signature (null when it declares none),
/// which has the raw entry (`Signature::raw`).
#[derive(Clone, Copy, Debug)]
pub struct HostTarget {
    pub fast: Option<crate::host::FastCall>,
    pub data: usize,
    pub signature: *const crate::host::Signature,
}

/// The host function an import's slot holds (`SlotTy::Host`, `imports.rs`), as compiled code calls
/// it: `None` when the slot holds no host function now (an optional import the host lacks). What
/// the slot holds from its link on is that function or, once its context is freed, undefined:
/// compiled code tests the slot for an object once, and the rest is constant.
pub fn import_target(p: &Proto, slot: usize) -> Option<HostTarget> {
    if !matches!(p.slot_type(slot)?, crate::vm::SlotTy::Host(_)) {
        return None;
    }
    let v = module_slot_value(p, slot);
    // SAFETY: the slot's value is alive while the module is; a native's `HostFn` while it is.
    unsafe {
        if !v.is_object() || (*v.ptr::<Header>()).kind != KIND_NATIVE {
            return None;
        }
        let host = (*v.ptr::<Native>()).host;
        (!host.is_null()).then(|| HostTarget { fast: (*host).fast, data: (*host).data as usize, signature: (*host).signature })
    }
}

/// The result compiled code got from a `CallI`'s fast entry (owned), as its representation `rep`
/// says (`calls::calli_result`): the value's bits, or `EXCEPTION` (a TypeError pending) for one of
/// no number where one is due.
pub unsafe extern "C" fn calli_result(vm: *mut Vm, r: u64, rep: u32) -> u64 {
    unsafe { super::calls::calli_result(vm, Value(r), rep).0 }
}

/// Whether `JIT_COMPILE` was asked for `p` yet, and the entry it gave.
pub fn compiled(p: &Proto) -> (bool, Option<crate::object::JitEntry>) {
    (p.jit_tried, p.jit_entry)
}

/// Records that `p` is compiled (or cannot be): what the JIT records of `p` when it compiled `p`
/// before its first call (a typed function its compiled callers call directly). Closures of `p`
/// made while the JIT waited take the code at their next call (`lazy_entry`).
///
/// # Safety
///
/// `p` is a live proto the JIT was not asked for yet (`jit_tried` false).
pub unsafe fn set_compiled(p: *mut Proto, entry: Option<crate::object::JitEntry>) {
    unsafe {
        (*p).jit_tried = true;
        (*p).jit_entry = entry;
    }
}

/// Frees the cell of `v`, whose last count compiled code has just given back (`decref`'s other
/// half).
///
/// # Safety
///
/// `v` is a heap value with a count of 0.
pub unsafe extern "C" fn free(v: u64) {
    unsafe { crate::object::free_object(Value(v).ptr::<Header>() as *mut Header) }
}

/// Where the lowest native stack address a nested run may reach is (`Runtime::stack_limit`), and the
/// margin compiled code keeps above it for its own calls (`native_stack_low`).
pub fn stack_limit_at() -> *const usize {
    unsafe { &raw const (*rt::rt()).stack_limit }
}
pub const STACK_RESERVE: usize = NATIVE_RESERVE;

/// Where `JIT_RET` is: the return address of a call compiled code makes (a raw pointer).
pub fn jit_ret() -> usize {
    (&raw const super::base::JIT_RET[0]) as usize
}

// ---------------------------------------------------------------------------------------------
// Arrays

/// `NewArr` of `n` values compiled code gathered at `vals` (each gives the array the count it
/// has: a number or a primitive, or a value moved out of the frame): the new array (owned).
///
/// # Safety
///
/// `vals` points to `n` values.
pub unsafe extern "C" fn new_array(vals: *const u64, n: usize) -> u64 {
    unsafe { Value::object(crate::object::new_array(vals as *const Value, n) as *const Header).0 }
}

/// `NewObj` with the shape `shape` (a word of the instruction) of `n` values compiled code gathered at
/// `vals` (each gives the object the count it has): the new object (owned), its slots past the
/// values undefined, as `op_newobj` makes it.
///
/// # Safety
///
/// `shape` is a literal's shape with room for `n` slots inline; `vals` points to `n` values.
pub unsafe extern "C" fn new_object(shape: u64, vals: *const u64, n: usize) -> u64 {
    unsafe {
        let shape = shape as *mut rt::Shape;
        let cap = (*shape).inline_cap as usize;
        let o = rt::alloc_cell(crate::object::OBJECT_HEAD + 8 * cap) as *mut Object;
        o.write(Object {
            obj: Obj { hdr: Header { rc: 1, kind: crate::object::KIND_OBJECT, a: 0, b: 0, c: 0 }, shape },
            extra: core::ptr::null_mut(),
        });
        let dst = inline_slots(o);
        for j in 0..cap {
            *dst.add(j) = if j < n { Value(*vals.add(j)) } else { Value::UNDEFINED };
        }
        Value::object(o as *const Header).0
    }
}

/// `ToDense` of `x` to the kind `int` says (0 `F64`, 1 `I32`): runs no code.
///
/// # Safety
///
/// `x` is a live value.
pub unsafe extern "C" fn to_dense(x: u64, int: u32) {
    unsafe { crate::dense::make(Value(x), if int == 1 { Ty::I32 } else { Ty::F64 }) }
}

/// The name an atom stands for (a property instruction's), for the JIT to recognise a `Math`
/// function by the name its callee was read under.
pub fn atom_name(atom: u32) -> String {
    rt::atom_name(atom)
}

// ---------------------------------------------------------------------------------------------
// The VM's small functions

/// `strict_eq` (`===`): runs no code.
pub extern "C" fn strict_eq(x: u64, y: u64) -> u32 {
    super::strict_eq(Value(x), Value(y)) as u32
}

/// `typeof v` (owned): runs no code.
pub extern "C" fn type_of(v: u64) -> u64 {
    crate::string::convert::type_of(Value(v)).0
}

/// IsLooselyEqual (`==`) of two values neither of which needs ToPrimitive (`ops.rs`): runs no
/// code.
pub extern "C" fn loose_eq_primitive(x: u64, y: u64) -> u32 {
    super::ops::loose_eq_primitive(Value(x), Value(y)) as u32
}

/// ToBoolean: runs no code.
pub extern "C" fn truthy(v: u64) -> u32 {
    super::truthy(Value(v)) as u32
}

/// Stores `n` registers of the frame at `base`, as `set` does: `pairs` holds each one's index and
/// value (a number or a primitive: no count to take), and the value each replaces is released.
/// What compiled code does before it leaves or runs an instruction that may read any register,
/// out of line: a store is a few instructions inline, this is one call for all of them.
///
/// # Safety
///
/// `pairs` points to `2 * n` words; every index is a register of the frame at `base`.
pub unsafe extern "C" fn store_regs(base: *mut Value, pairs: *const u64, n: usize) {
    unsafe {
        for j in 0..n {
            let r = *pairs.add(2 * j) as usize;
            set(base.add(r), Value(*pairs.add(2 * j + 1)));
        }
    }
}

/// Releases the heap values in the `n` registers of the frame at `base` that `regs` lists (each
/// slot left undefined): a compiled return's release (`JIT_DONE`) of more registers than it does
/// inline.
///
/// # Safety
///
/// `base` is a frame; `regs` points to `n` of its registers' indices.
pub unsafe extern "C" fn release_list(base: *mut Value, regs: *const u8, n: usize) {
    unsafe {
        for j in 0..n {
            let p = base.add(*regs.add(j) as usize);
            let x = *p;
            if x.is_heap() {
                *p = Value::UNDEFINED;
                crate::object::decref(x);
            }
        }
    }
}

/// Gives back a count of a heap value: what `set` does with the value a store replaces.
///
/// # Safety
///
/// `v` is a heap value whose count the caller owns.
pub unsafe extern "C" fn release(v: u64) {
    unsafe { crate::object::decref(Value(v)) }
}

/// Makes the `n` slots from `p` hold nothing to release: each heap value there is released and
/// the slot left undefined. Compiled code calls it, from a cold block, before it writes a frame
/// above its registers with plain stores (a direct call's, a host function's lent arguments) and
/// one of the slots it writes holds a heap value: a dead register of an interpreted frame
/// further out, which the frame rules let lie above the frames inside it (docs/interpreter.md,
/// "Frames"). It is dead, so releasing it now is what the owner's next `set` there or its
/// return would do.
///
/// # Safety
///
/// `p..p + n` is on the register stack, above every live register.
pub unsafe extern "C" fn clear_slots(p: *mut Value, n: u64) {
    unsafe {
        for j in 0..n as usize {
            let x = *p.add(j);
            if x.is_heap() {
                *p.add(j) = Value::UNDEFINED;
                crate::object::decref(x);
            }
        }
    }
}
