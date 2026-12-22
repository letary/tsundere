//! What compiled code needs of the interpreter (the `jit` feature, which `tsundere-jit` turns on):
//! the layout its inline paths read, the steps, and the calls of the VM that are not exits.
//!
//! (In files: this one has the layout compiled code reads and the steps; `typed_arrays.rs`,
//! `props.rs`, `calls.rs`, `direct.rs` (direct calls, call sites, functions compiled for their
//! callers) and `arrays.rs` have what compiled code calls, by subject.)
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
    /// `Shape::typed` (a `bool`): the shape is a typed layout.
    pub const SHAPE_TYPED: i32 = offset_of!(crate::shape::Shape, typed) as i32;
    /// `GetPropN`'s C at and past this names a slot of the overflow array (`interp/fields.rs`).
    pub const NUM_EXTRA: i64 = crate::interp::fields::NUM_EXTRA as i64;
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
    /// A string's length in units (a `u32`, at most `string::MAX_LEN`).
    pub const STR_LEN: i32 = offset_of!(crate::string::Str, len) as i32;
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
    /// An accessor pair's getter (`GuardGetter`'s test).
    pub const ACCESSOR_GET: i32 = offset_of!(crate::object::Accessor, get) as i32;
    pub const CLOSURE_CODE: i32 = offset_of!(Closure, code) as i32;
    pub const CLOSURE_DIRECT: i32 = offset_of!(Closure, direct) as i32;
    /// `Header::b` (a closure's register count) and `Header::a` (its parameter count).
    pub const HDR_B: i32 = offset_of!(Header, b) as i32;
    /// `Header::c`: a native's mark (`quick_fn`).
    pub const HDR_C: i32 = offset_of!(Header, c) as i32;
    pub const VM_STACK_END: i32 = offset_of!(crate::vm::Vm, stack_end) as i32;
    /// `Vm::native.top`: where an entry into the VM from a native's call puts its frames, which a
    /// raw call of a host function from compiled code sets as a native's call does.
    pub const VM_NATIVE_TOP: i32 = (offset_of!(crate::vm::Vm, native) + offset_of!(crate::vm::NativeCall, top)) as i32;
    pub const PROTO_FLAGS: i32 = offset_of!(crate::vm::Proto, flags) as i32;
    pub const PROTO_INST_SHAPE: i32 = offset_of!(crate::vm::Proto, inst_shape) as i32;
    pub const PROTO_INST_FN_SHAPE: i32 = offset_of!(crate::vm::Proto, inst_fn_shape) as i32;
    pub const PROTO_INST_PROTO_SLOT: i32 = offset_of!(crate::vm::Proto, inst_proto_slot) as i32;
    pub const PROTO_INST_FREE: i32 = offset_of!(crate::vm::Proto, inst_free) as i32;
    pub const PROTO_INST_EPOCH: i32 = offset_of!(crate::vm::Proto, inst_epoch) as i32;
    pub const PROTO_INST_EPOCH_AT: i32 = offset_of!(crate::vm::Proto, inst_epoch_at) as i32;
    pub const PROTO_INST_ZEROS: i32 = offset_of!(crate::vm::Proto, inst_zeros_at) as i32;
    pub const PROTO_INST_NZEROS: i32 = offset_of!(crate::vm::Proto, inst_nzeros) as i32;
    /// `Proto::inst_whole`: a byte, whether the instance shape is the layout of the class's own
    /// fields (`NewStruct` of an ordinary class).
    pub const PROTO_INST_WHOLE: i32 = offset_of!(crate::vm::Proto, inst_whole) as i32;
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

/// The bits of `DefField`'s last cache word (`define::op_deffield`), which compiled code reads.
pub mod field_word {
    pub use crate::interp::define::{FIELD_F64 as F64, FIELD_I32 as I32, FIELD_SLOT as SLOT, FIELD_THERE as THERE};
}

mod typed_arrays;
mod props;
mod calls;
mod direct;
mod arrays;

pub use self::typed_arrays::*;
pub use self::props::*;
pub use self::calls::*;
pub use self::direct::*;
pub use self::arrays::*;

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

/// The cache the sites that see several shapes share (`poly.rs`), as compiled code probes it for
/// a read: the table, an entry's size and the offsets of its shape, payload, name and epoch, the
/// index mask, the name's multiplier in the hash (the shape's address shifted right by 4, xor the
/// name times it), and the payload's low bits for an own inline slot and a slot up the chain.
pub struct PolyTable {
    pub table: *const u8,
    pub entry: usize,
    pub shape: i32,
    pub payload: i32,
    pub atom: i32,
    pub epoch: i32,
    pub mask: usize,
    pub name_mul: usize,
    pub get_inline: usize,
    pub get_chain: usize,
}

pub fn poly_table() -> PolyTable {
    use crate::interp::poly::{self, raw};
    PolyTable {
        table: raw::table(),
        entry: raw::ENTRY,
        shape: raw::SHAPE as i32,
        payload: raw::PAYLOAD as i32,
        atom: raw::ATOM as i32,
        epoch: raw::EPOCH as i32,
        mask: raw::MASK,
        name_mul: raw::NAME_MUL,
        get_inline: poly::GET_INLINE,
        get_chain: poly::GET_CHAIN,
    }
}

/// Where the prototype epoch is (`shape.rs`): `GetPropProto`'s guard compares it.
pub fn proto_epoch() -> *const u32 {
    unsafe { &raw const (*rt::rt()).proto_epoch }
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

/// The step of a converting field read (`GetFieldNF` / `GetFieldNW`): the handler of the opcode
/// the site has now, which a slow path may have turned into `GetPropN` (`interp/fields.rs`,
/// `quicken`) while code compiled for the field read still steps it. Its cache then holds a shape
/// whose slot may hold any value, which only `GetPropN` reads.
unsafe extern "C" fn field_num_step(pc: *const u32, base: *mut Value, vm: *mut Vm) -> u32 {
    unsafe {
        step(pc, base, vm, |s, i| match crate::opcode::op_of(i) {
            Op::GetFieldNF => super::fields::op_getfieldnf(s, i),
            Op::GetFieldNW => super::fields::op_getfieldnw(s, i),
            _ => super::fields::op_getpropn(s, i),
        })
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
            t[Op::GetFieldNF as usize] = Some(field_num_step as StepFn);
            t[Op::GetFieldNW as usize] = Some(field_num_step as StepFn);
            t
        };
    };
}

for_each_op!(steps);

