//! The native function contract: the one interface every builtin is written against
//! (`crates/builtins/README.md` is the guide; docs/interpreter.md, "Calls").
//! The builtins are a crate of their own (`tsundere-builtins`) that sees only this module.
//!
//! A builtin is a safe Rust function
//!
//! ```text
//! fn(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw>
//! ```
//!
//! - [`Handle`] is a JS value that owns one reference: `Clone` takes a count, `Drop` gives it
//!   back, so a builtin can neither forget a release nor release twice. `this` and the arguments
//!   are borrowed from the caller's frame, which owns them for the duration of the call.
//! - [`Throw`] says "an exception is pending in the VM"; only the VM's methods make one, so `?`
//!   propagates a JS exception and nothing else.
//! - [`Cx`] is everything a builtin may ask of the VM: making heap values, the conversions,
//!   property access, calling back into JS, throwing. It calls the VM's own functions; a meaning
//!   (ToString, a property read, ...) is never written a second time here.
//!
//! What a builtin can do with this module alone cannot corrupt a count or keep a dangling value:
//! the only references it hands out point into the caller's frame (`this`, `args`, alive for the
//! call) or into an immutable string a handle keeps alive (`Handle::as_units`). Nothing gives a
//! view into mutable heap storage (an array's elements), which JS code run through `Cx::call`
//! could reallocate; the one mutable view, the units `Cx::latin1_string` lends its closure, is
//! of a string nothing else holds yet, while the `Cx` is borrowed and no JS can run.
//!
//! `Handle` methods read a value and never allocate, throw or run JS; anything that can is a
//! `Cx` method (`cx.rs`).

pub mod collection;
mod cx;
mod cx_bigint;
mod cx_buffer;
mod cx_define;
mod cx_iter;
mod cx_json;
mod cx_json_parse;
mod cx_own;
mod cx_sort;
mod name;
mod register;

pub use crate::error::Kind as ErrorKind;
pub use crate::string::convert::{CycleGuard, FUNCTION_TEXT};
/// Whether a code unit is WhiteSpace or LineTerminator: what `trim` removes and what StringToNumber,
/// `parseInt` and `parseFloat` skip.
pub use crate::string::convert::is_space;
pub use crate::string::{StrBuf, Units};
/// ToPrimitive's hint (`Cx::to_primitive`).
pub use crate::string::primitive::Hint;
pub use crate::interp::{GenStep, ResumeMode};
/// A property descriptor (`Cx::own_property`, `Cx::define_property`).
pub use crate::descriptor::Descriptor;
/// How far an object is closed (`Cx::close`, `Cx::is_closed`).
pub use crate::shape::Integrity;
pub use crate::typedarray::{Elem, MAX_BYTES};
pub use crate::weak::Weak;
pub use cx::Cx;
pub use cx_json::{JsonKey, JsonSteps, JsonVia, JsonWalk, quote_json};
pub(crate) use cx_json::release_spare as release_json_spare;
pub use cx_json_parse::ShapeHint;
pub use cx_sort::{Difference, NUMBER_TEXT_MAX};
pub use name::{Key, KeyRef, Name};
pub use register::{Class, Global, Intrinsic, MathKernel, Method, Realm, Table, WellKnown};

/// What kind of function a value is (`Handle::function_kind`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FunctionKind {
    /// A function, an arrow, a method, a native or a bound function.
    Plain,
    /// A class constructor.
    Class,
    Generator,
    Async,
    AsyncGenerator,
}

use crate::interp;
use crate::object::{Array, Header, KIND_ARRAY, KIND_OBJECT, decref, incref};
use crate::string;
use crate::value::Value;
use core::marker::PhantomData;
use core::pat::pattern_type;

/// A native function: what a builtin is (see the module documentation).
pub type NativeFn = fn(&mut Cx, &Handle, Args) -> Result<Handle, Throw>;

// ---------------------------------------------------------------------------------------------
// Handle

/// The bits of a value that is not `Value::EXCEPTION`: every bit pattern but that one, so that
/// `Result<Handle, Throw>` needs no tag. `Err(Throw)` is stored as the EXCEPTION pattern itself,
/// and a native's result is already what the interpreter tests (`call_native` converts nothing).
/// The pattern is the EXCEPTION bits as an i64 (or-patterns need a signed base type).
type Bits = pattern_type!(i64 is ..=-1125899906842369 | -1125899906842367..);

const _: () = assert!(Value::EXCEPTION.0 as i64 == -1125899906842368);
// The niche is the point of `Bits`: without it every native call pays a tag test.
const _: () = assert!(size_of::<Result<Handle, Throw>>() == 8);

/// A JS value owning one reference. The same bits as the VM's raw `Value`
/// (`#[repr(transparent)]`), which is what lets the VM lend a frame's registers out as
/// `&[Handle]` without copying them: a register never holds `Value::EXCEPTION`, the one pattern
/// a handle cannot have.
///
/// Not `Send` / `Sync`: the counts are not atomic and the heap is the VM's.
#[repr(transparent)]
pub struct Handle {
    bits: Bits,
    _vm: PhantomData<*const ()>,
}

/// What a missing argument reads as (`Args::get`).
const UNDEFINED: &Handle = &Handle::undefined();

impl Clone for Handle {
    #[inline(always)]
    fn clone(&self) -> Handle {
        let v = self.raw();
        if v.is_heap() {
            unsafe { incref(v) };
        }
        Handle::wrap(v)
    }
}

impl Drop for Handle {
    #[inline(always)]
    fn drop(&mut self) {
        let v = self.raw();
        if v.is_heap() {
            unsafe { decref(v) };
        }
    }
}

/// Undefined: what a place no value was put in reads as.
impl Default for Handle {
    #[inline(always)]
    fn default() -> Handle {
        Handle::undefined()
    }
}

impl core::fmt::Debug for Handle {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        // SAFETY: a handle owns a count on its value, so the cell is alive.
        f.write_str(&unsafe { crate::value::debug_text(self.raw()) })
    }
}

impl Handle {
    /// The one constructor. `v` is not `EXCEPTION`: every caller makes or receives a real value.
    #[inline(always)]
    const fn wrap(v: Value) -> Handle {
        debug_assert!(v.0 != Value::EXCEPTION.0);
        Handle { bits: unsafe { core::mem::transmute::<i64, Bits>(v.0 as i64) }, _vm: PhantomData }
    }

    pub const fn undefined() -> Handle {
        Handle::wrap(Value::UNDEFINED)
    }

    pub const fn null() -> Handle {
        Handle::wrap(Value::NULL)
    }

    pub const fn bool(b: bool) -> Handle {
        Handle::wrap(Value::bool(b))
    }

    pub const fn int(i: i32) -> Handle {
        Handle::wrap(Value::int(i))
    }

    /// Any number. One that is an int32 (not -0) is stored as one, as a literal would be: the
    /// interpreter's fast paths (an array index, integer arithmetic) test for that form.
    #[inline(always)]
    pub fn number(f: f64) -> Handle {
        Handle::wrap(Value::literal(f))
    }

    /// An integer (an index, a length, a count): an int32 when it fits, else the double, exact up
    /// to 2^53. Cheaper than `number` for a value that is known to be integral.
    #[inline(always)]
    pub fn integer(n: i64) -> Handle {
        Handle::wrap(Value::integer(n))
    }

    /// Takes over a reference the VM made (the result of a VM function, the pending exception).
    #[inline(always)]
    pub(crate) fn from_raw(v: Value) -> Handle {
        Handle::wrap(v)
    }

    /// Gives the reference to the VM.
    #[inline(always)]
    pub(crate) fn into_raw(self) -> Value {
        let v = self.raw();
        core::mem::forget(self);
        v
    }

    /// The bits, borrowed: the VM's functions take values this way.
    #[inline(always)]
    pub(crate) fn raw(&self) -> Value {
        Value(unsafe { core::mem::transmute::<Bits, i64>(self.bits) } as u64)
    }

    /// A frame slot seen as a handle. The frame keeps the value for as long as `'a`.
    #[inline(always)]
    pub(crate) unsafe fn borrow<'a>(p: *const Value) -> &'a Handle {
        unsafe { &*(p as *const Handle) }
    }

    // --- kinds

    pub fn is_undefined(&self) -> bool {
        self.raw() == Value::UNDEFINED
    }

    pub fn is_null(&self) -> bool {
        self.raw() == Value::NULL
    }

    /// Undefined or null: what RequireObjectCoercible rejects.
    pub fn is_nullish(&self) -> bool {
        self.is_undefined() || self.is_null()
    }

    pub fn is_bool(&self) -> bool {
        self.raw() == Value::TRUE || self.raw() == Value::FALSE
    }

    #[inline(always)]
    pub fn is_number(&self) -> bool {
        self.raw().is_int() || self.raw().is_double()
    }

    pub fn is_string(&self) -> bool {
        self.raw().is_string()
    }

    pub fn is_symbol(&self) -> bool {
        self.raw().is_symbol()
    }

    #[inline]
    pub fn is_bigint(&self) -> bool {
        self.raw().is_bigint()
    }

    /// A well-known symbol.
    pub fn well_known(s: WellKnown) -> Handle {
        Handle::from_raw(Value::symbol(s.key()))
    }

    /// An object of any kind: a plain object, an array, a function.
    pub fn is_object(&self) -> bool {
        self.raw().is_object()
    }

    #[inline(always)]
    pub fn is_array(&self) -> bool {
        self.kind() == Some(KIND_ARRAY)
    }

    /// IsCallable: a JS function, a native one, a bound one.
    pub fn is_callable(&self) -> bool {
        self.raw().is_object() && unsafe { crate::object::is_callable(self.raw().ptr()) }
    }

    /// An error object (JS's `[[ErrorData]]`): what an error constructor makes and the VM raises,
    /// not the prototypes they inherit from.
    pub fn is_error(&self) -> bool {
        self.kind() == Some(KIND_OBJECT) && unsafe { crate::error::is_error_object(self.raw().ptr()) }
    }

    /// An object the realm made from a builtin's table (a prototype, `Math`, `JSON`): its mark
    /// (`Object`'s `hdr.a` = 1, object.rs).
    pub fn is_builtin(&self) -> bool {
        self.kind() == Some(KIND_OBJECT) && unsafe { (*self.raw().ptr::<Header>()).a == 1 }
    }

    #[inline(always)]
    fn kind(&self) -> Option<u8> {
        self.raw().is_object().then(|| unsafe { (*self.raw().ptr::<Header>()).kind })
    }

    /// What kind of function this is, as an inspector names it (node's `[class A]`,
    /// `[AsyncFunction: f]`, `console.log`): `None` for anything that is not callable. A native,
    /// a bound function and a callable proxy are `Plain`.
    pub fn function_kind(&self) -> Option<FunctionKind> {
        if !self.is_callable() {
            return None;
        }
        if self.kind() != Some(crate::object::KIND_CLOSURE) {
            return Some(FunctionKind::Plain);
        }
        let flags = unsafe { crate::func::flags(self.raw().ptr::<crate::object::Obj>()) };
        let (generator, asynk) = (flags & crate::func::GENERATOR != 0, flags & crate::func::ASYNC != 0);
        Some(match (generator, asynk) {
            (true, true) => FunctionKind::AsyncGenerator,
            (true, false) => FunctionKind::Generator,
            (false, true) => FunctionKind::Async,
            _ if flags & crate::func::CLASS != 0 => FunctionKind::Class,
            _ => FunctionKind::Plain,
        })
    }

    /// When this is a proxy: the object it stands for (its target's target, to the end), and
    /// whether a proxy on the way was revoked. Reading it runs no trap: what an inspector shows
    /// of a proxy (node's `console.log`).
    pub fn proxy_target(&self) -> Option<(Handle, bool)> {
        unsafe {
            let mut v = self.raw();
            if !crate::proxy::is_proxy(v) {
                return None;
            }
            let mut revoked = false;
            while crate::proxy::is_proxy(v) {
                revoked |= (*v.ptr::<Header>()).b != 0;
                v = (*v.ptr::<crate::object::Proxy>()).target;
            }
            incref(v);
            Some((Handle::from_raw(v), revoked))
        }
    }

    /// The array, when this is one (`Cx` reads and changes it; it never leaves this module).
    #[inline(always)]
    pub(crate) fn array(&self) -> Option<*mut Array> {
        // An array with holes takes the generic paths, which know what a hole reads as; so does
        // a closed one (frozen, sealed), whose writes they refuse. A dense one is here: `Cx`
        // converts what it stores (`dense.rs`).
        (self.is_array() && unsafe { (*self.raw().ptr::<Header>()).a } & !crate::object::DENSE == 0).then(|| self.raw().ptr::<Array>())
    }

    /// A dense array (`f64[]` / `i32[]`, `dense.rs`): its elements are numbers of its kind, and
    /// it has no holes. A builtin that removes its last element pops it (a `delete` of an
    /// element is a TypeError there).
    pub fn is_dense_array(&self) -> bool {
        self.is_array() && unsafe { crate::dense::kind(self.raw().ptr()) }.is_some()
    }

    // --- the value of a value already of that kind

    /// The number, when this is a number.
    #[inline(always)]
    pub fn as_f64(&self) -> Option<f64> {
        self.raw().to_f64()
    }

    /// The number, when this is a number held as an int32 (`Value::int`); `None` for a double, an
    /// integral one too. The first test of a path that reads numbers fast (a host's fast entry).
    #[inline(always)]
    pub fn as_int_held(&self) -> Option<i32> {
        self.raw().is_int().then(|| self.raw().as_int())
    }

    /// The number, when this is a number whose value is an int32 (-0 is not).
    pub fn as_i32(&self) -> Option<i32> {
        if self.raw().is_int() {
            return Some(self.raw().as_int());
        }
        let f = self.as_f64()?;
        let i = f as i32;
        (i as f64 == f && (i != 0 || f.is_sign_positive())).then_some(i)
    }

    pub fn as_bool(&self) -> Option<bool> {
        self.is_bool().then(|| self.raw() == Value::TRUE)
    }

    /// The number nearest to a BigInt's value (`Number(x)`: ties to even, an infinity past the
    /// largest double), when this is a BigInt.
    #[inline]
    pub fn bigint_to_f64(&self) -> Option<f64> {
        self.is_bigint().then(|| unsafe { crate::bigint::to_f64(self.raw()) })
    }

    /// A BigInt's decimal text (`-` first for a negative one), when this is a BigInt.
    pub fn bigint_decimal(&self) -> Option<String> {
        self.is_bigint().then(|| String::from_utf8_lossy(&unsafe { crate::bigint::text(self.raw(), 10) }).into_owned())
    }

    /// A BigInt's value as an `i64`, when this is a BigInt that fits one.
    pub fn bigint_to_i64(&self) -> Option<i64> {
        self.is_bigint().then(|| unsafe { crate::bigint::to_i64(self.raw()) }).flatten()
    }

    /// The code units of a string, borrowed: a string never changes, and this handle keeps it
    /// alive for as long as the borrow.
    pub fn as_units(&self) -> Option<Units<'_>> {
        self.is_string().then(|| unsafe { string::units(self.raw().ptr()) })
    }

    // --- the operations that only read the value (they cannot throw or run JS)

    /// The value as a message shows it (a primitive's text, an object's fixed text, cut short):
    /// no JS runs.
    pub fn describe(&self) -> String {
        crate::error::describe(self.raw())
    }

    /// ToBoolean.
    pub fn to_boolean(&self) -> bool {
        interp::truthy(self.raw())
    }

    /// IsStrictlyEqual (`===`): numbers by value (NaN unequal, -0 equal to 0), strings by
    /// contents, everything else by identity.
    pub fn strict_equals(&self, other: &Handle) -> bool {
        interp::strict_eq(self.raw(), other.raw())
    }

    /// SameValue (`Object.is`): `===` except that NaN equals NaN and -0 differs from 0.
    pub fn same_value(&self, other: &Handle) -> bool {
        match (self.as_f64(), other.as_f64()) {
            (Some(x), Some(y)) if x.is_nan() || y.is_nan() => x.is_nan() && y.is_nan(),
            (Some(x), Some(y)) => x == y && x.is_sign_negative() == y.is_sign_negative(),
            _ => self.strict_equals(other),
        }
    }

    /// SameValueZero (`includes`, `Map` keys): `===` except that NaN equals NaN.
    pub fn same_value_zero(&self, other: &Handle) -> bool {
        match (self.as_f64(), other.as_f64()) {
            (Some(x), Some(y)) => x == y || (x.is_nan() && y.is_nan()),
            _ => self.strict_equals(other),
        }
    }

    /// A 64-bit hash under SameValueZero: two values it calls equal hash alike, so a table keyed
    /// by it (`Map`, `Set`) finds a key by its hash first. A string hashes its UTF-16 units
    /// (whichever width its cell stores them in) to 32 bits, which the string keeps once asked
    /// (`string::keep_hash`: a key looked up again is not hashed again); a number its double with
    /// -0 taken as +0 and every NaN as one, a BigInt its value, anything else (an object, a
    /// symbol, a boolean, undefined, null) its bits: its identity. The hash has no seed, so a
    /// program can choose keys that collide.
    #[inline]
    pub fn same_value_zero_hash(&self) -> u64 {
        let v = self.raw();
        if v.is_int() {
            // The number's case below for a number that is never NaN or -0.
            return fold_mul((v.as_int() as f64).to_bits() ^ HASH_K0, HASH_K1);
        }
        if v.is_string() {
            return unsafe { string_hash(v.ptr()) } as u64;
        }
        let bits = match v.to_f64() {
            // `+ 0.0` turns -0 into +0 and keeps every other number.
            Some(f) if f.is_nan() => f64::NAN.to_bits(),
            Some(f) => (f + 0.0).to_bits(),
            None if v.is_bigint() => return bigint_hash(v),
            None => v.0,
        };
        fold_mul(bits ^ HASH_K0, HASH_K1)
    }
}

// The constants and the mixing step of the atoms' hash (`rt::name_hash`).
const HASH_K0: u64 = 0x243f_6a88_85a3_08d3;
const HASH_K1: u64 = 0x1319_8a2e_0370_7344;

/// A 64 x 64 -> 128-bit product with its halves folded: every input bit reaches the low half.
#[inline(always)]
fn fold_mul(x: u64, y: u64) -> u64 {
    let p = x as u128 * y as u128;
    p as u64 ^ (p >> 64) as u64
}

/// The hash of a string's units, four at a time as the lanes of a word: a Latin-1 cell's bytes
/// are widened to the lanes a wide cell's units already are, so equal strings hash alike
/// whichever width they are stored in. The length is in the seed, so the short last word needs
/// no padding rule.
/// A BigInt's hash for `same_value_zero_hash` (out of line: it is the rare key).
#[inline(never)]
fn bigint_hash(v: Value) -> u64 {
    unsafe { crate::bigint::hash(v) }
}

/// A string's hash for `same_value_zero_hash`: the one it keeps, or its units' (32 bits of
/// `units_hash`), which it keeps from now on while it has no atom.
#[inline(always)]
unsafe fn string_hash(s: *mut string::Str) -> u32 {
    unsafe {
        if let Some(h) = string::kept_hash(s) {
            return h;
        }
        let h = units_hash(string::units(s)) as u32;
        string::keep_hash(s, h);
        h
    }
}

fn units_hash(u: Units) -> u64 {
    /// Four bytes spread into four 16-bit lanes.
    #[inline(always)]
    fn widen(b: [u8; 4]) -> u64 {
        let x = u32::from_le_bytes(b) as u64;
        let x = (x | x << 16) & 0x0000_ffff_0000_ffff;
        (x | x << 8) & 0x00ff_00ff_00ff_00ff
    }
    let n = u.len();
    let mut h = (n as u64).wrapping_mul(HASH_K1) ^ HASH_K0;
    match u {
        Units::Narrow(b) => {
            let mut chunks = b.chunks_exact(4);
            for c in &mut chunks {
                h = fold_mul(h ^ widen([c[0], c[1], c[2], c[3]]), HASH_K1);
            }
            let rest = chunks.remainder();
            if !rest.is_empty() {
                let mut w = [0u8; 4];
                w[..rest.len()].copy_from_slice(rest);
                h = fold_mul(h ^ widen(w), HASH_K1);
            }
        }
        Units::Wide(w) => {
            let mut chunks = w.chunks_exact(4);
            let lanes = |c: &[u16]| c.iter().enumerate().fold(0u64, |x, (i, &unit)| x | (unit as u64) << (16 * i));
            for c in &mut chunks {
                h = fold_mul(h ^ lanes(c), HASH_K1);
            }
            let rest = chunks.remainder();
            if !rest.is_empty() {
                h = fold_mul(h ^ lanes(rest), HASH_K1);
            }
        }
    }
    fold_mul(h, HASH_K0)
}

// ---------------------------------------------------------------------------------------------
// Args

/// The arguments of a call, borrowed from the caller's frame. There is no indexing operator: an
/// argument that was not passed reads as undefined through `get`, so a builtin cannot index out
/// of range.
#[derive(Clone, Copy)]
pub struct Args<'a>(&'a [Handle]);

impl<'a> Args<'a> {
    /// `n` arguments from `p` on. The frame keeps them for as long as `'a`.
    #[inline(always)]
    pub(crate) unsafe fn borrow(p: *const Value, n: usize) -> Args<'a> {
        Args(unsafe { core::slice::from_raw_parts(p as *const Handle, n) })
    }

    /// Argument `i`, or undefined when fewer were passed.
    #[inline(always)]
    pub fn get(&self, i: usize) -> &'a Handle {
        self.0.get(i).unwrap_or(UNDEFINED)
    }

    /// How many were passed.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn iter(&self) -> core::slice::Iter<'a, Handle> {
        self.0.iter()
    }

    /// All of them, to pass on (`Cx::call`).
    pub fn as_slice(&self) -> &'a [Handle] {
        self.0
    }
}

// ---------------------------------------------------------------------------------------------
// Trace

/// What the data of an object with native data (`Cx::new_instance_with`) must be able to do:
/// show the collector the values it holds. A value held twice is shown twice.
///
/// The rule that keeps the collector sound: show **only** `Handle`s the data owns, each once per
/// count it holds. A value left out is merely never collected through this object (the data
/// keeps it alive as if the program did); one shown that the data does not own would be freed
/// under whoever does. Data that holds no value takes the default.
pub trait Trace {
    fn trace(&self, visit: &mut dyn FnMut(&Handle)) {
        let _ = visit;
    }
}

// ---------------------------------------------------------------------------------------------
// Throw

/// An exception is pending in the VM: the error of every fallible `Cx` method. Only the VM makes
/// one, so a builtin either propagates it (`?`), takes the value out (`Cx::catch`), or makes a
/// new one (`Cx::throw`, `Cx::type_error`, ...).
#[must_use = "an exception is pending: return it, or take it with `Cx::catch`"]
#[derive(Debug)]
pub struct Throw {
    _private: (),
}

impl Throw {
    pub(crate) fn pending() -> Throw {
        Throw { _private: () }
    }
}
