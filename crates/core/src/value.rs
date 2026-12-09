//! The 8-byte NaN-boxed value.
//!
//! A double is stored as is. Everything else lives above the hardware default NaN
//! (`0xFFF8_0000_0000_0000`), which stays a double: arithmetic on canonical NaNs only ever
//! produces that pattern or its positive twin, so results of `+ - * /` need no canonicalisation.
//! A double that comes from anywhere else (libm, raw bytes) goes through [`Value::number`].
//!
//! ```text
//! top 16 bits   meaning
//! ..= FFF8      double (FFF8 with a zero payload is the default NaN)
//! FFF8          object pointer (payload != 0)   \
//! FFF9          string pointer                   } refcounted: one range check
//! FFFA          closure cell                     |
//! FFFB          BigInt pointer (`bigint.rs`)    /
//! FFFC          undefined / null / false / true (and the reserved `EXCEPTION`)
//! FFFD          symbol: the payload is its key (`rt.rs`, "Symbols"); not refcounted
//! FFFF          int32
//! ```
//!
//! `Value` is the raw, `Copy` form the interpreter keeps in registers; it carries no ownership.
//! Reference counts are moved by hand in the interpreter (`incref` / `decref` in `object.rs`).
//!
//! Outside this crate a value is opaque: its bits can be read (`bits`), and made only from a
//! number or a primitive, or with `unsafe` (`from_bits`), so safe code cannot forge a pointer.
//! Every public function that reads the cell a heap value points to is `unsafe`, with what the
//! caller must guarantee written down: a `Value` does not keep its cell alive (`native::Handle`
//! is the owning form).

use crate::object::Header;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct Value(pub(crate) u64);

// A value may point into the VM's heap, whose counts are not atomic and whose state is the
// process's (rt.rs): it stays on the thread that runs the VM.
impl !Send for Value {}
impl !Sync for Value {}

// The public ones are the layout compiled code tests inline (crates/jit).
pub const DEFAULT_NAN: u64 = 0xFFF8_0000_0000_0000;
pub const HEAP_FIRST: u64 = DEFAULT_NAN + 1;
pub const HEAP_SPAN: u64 = (4 << 48) - 1;
const OBJECT_SPAN: u64 = (1 << 48) - 1;
pub(crate) const TAG_OBJECT: u64 = 0xFFF8 << 48;
pub(crate) const TAG_STRING: u64 = 0xFFF9 << 48;
const TAG_CELL: u64 = 0xFFFA << 48;
pub(crate) const TAG_BIGINT: u64 = 0xFFFB << 48;
const TAG_SPECIAL: u64 = 0xFFFC << 48;
pub(crate) const TAG_SYMBOL: u64 = 0xFFFD << 48;
pub const INT_BASE: u64 = 0xFFFF << 48;
pub const PTR_MASK: u64 = (1 << 48) - 1;

impl Value {
    pub const UNDEFINED: Value = Value(TAG_SPECIAL);
    pub const NULL: Value = Value(TAG_SPECIAL | 1);
    pub const FALSE: Value = Value(TAG_SPECIAL | 2);
    pub const TRUE: Value = Value(TAG_SPECIAL | 3);
    /// What a slow path or a native function returns to say "an exception is pending": the
    /// thrown value is in `Vm::exception` (`error.rs`). Above the `LoadPrim` operands, so no
    /// instruction makes it; it is never stored in a register and no program sees it.
    pub const EXCEPTION: Value = Value(TAG_SPECIAL | 0x100);
    /// An array's element that is not there (`object::Array`): a pattern of the special tag
    /// that is stored in an array's elements only. Every reader of them turns it into
    /// undefined; it is never in a register and no program sees it.
    pub(crate) const HOLE: Value = Value(TAG_SPECIAL | 0x103);

    /// The value with these bits.
    ///
    /// # Safety
    ///
    /// `bits` are those of a value: a number, a primitive, or a heap pattern (`is_heap`) that
    /// points to a live cell of the kind its tag says, which the caller keeps alive (owns a count
    /// on, or borrows from an owner) for as long as the value is used. The VM's functions that
    /// read a heap value trust this.
    #[inline(always)]
    pub const unsafe fn from_bits(bits: u64) -> Value {
        Value(bits)
    }

    /// The bits (what compiled code and constant tables compare and embed).
    #[inline(always)]
    pub const fn bits(self) -> u64 {
        self.0
    }

    /// `UNDEFINED`, `NULL`, `FALSE`, `TRUE` by index 0..=3 (the `LoadPrim` operand).
    #[inline(always)]
    pub const fn prim(n: u32) -> Value {
        Value(TAG_SPECIAL | n as u64)
    }

    #[inline(always)]
    pub const fn int(i: i32) -> Value {
        Value(INT_BASE | i as u32 as u64)
    }

    #[inline(always)]
    pub const fn bool(b: bool) -> Value {
        Value(TAG_SPECIAL | 2 | b as u64)
    }

    /// A double produced by hardware arithmetic on values that were already valid. Crate-private:
    /// a NaN with any other payload would read as a tagged value (`number` is the public form).
    #[inline(always)]
    pub(crate) fn double(f: f64) -> Value {
        Value(f.to_bits())
    }

    /// A double from an untrusted source: any NaN becomes the canonical one.
    #[inline(always)]
    pub fn number(f: f64) -> Value {
        if f.is_nan() { Value(f64::NAN.to_bits()) } else { Value(f.to_bits()) }
    }

    /// An integer (an index, a length, a count): an int32 when it fits, else the double, exact up
    /// to 2^53. Cheaper than `literal` for a value known to be integral. The one form of an
    /// integer key the element paths take, and what `Handle::integer` makes.
    #[inline(always)]
    pub fn integer(n: i64) -> Value {
        if n as i32 as i64 == n { Value::int(n as i32) } else { Value::large_integer(n) }
    }

    // Out of line: computed inline, the conversion runs on every call, needed or not.
    #[cold]
    #[inline(never)]
    fn large_integer(n: i64) -> Value {
        Value::number(n as f64)
    }

    /// The number as the engine would produce it from a literal: an int32 when it is one.
    #[inline(always)]
    pub fn literal(f: f64) -> Value {
        let i = trunc_i32(f);
        // `i == 0` with `f == 0` is +0 only if the bits are zero: -0 stays a double.
        if i as f64 == f && (i != 0 || f.to_bits() == 0) { Value::int(i) } else { Value::number(f) }
    }

    #[inline(always)]
    pub(crate) fn object(p: *const Header) -> Value {
        debug_assert!(!p.is_null() && (p as u64) <= PTR_MASK);
        Value(TAG_OBJECT | p as u64)
    }

    /// A string cell (`string/mod.rs`).
    #[inline(always)]
    pub(crate) fn string(p: *const Header) -> Value {
        debug_assert!(!p.is_null() && (p as u64) <= PTR_MASK);
        Value(TAG_STRING | p as u64)
    }

    /// A BigInt cell (`bigint.rs`): refcounted and immutable, as a string is.
    #[inline(always)]
    pub(crate) fn bigint(p: *const Header) -> Value {
        debug_assert!(!p.is_null() && (p as u64) <= PTR_MASK);
        Value(TAG_BIGINT | p as u64)
    }

    /// A closure cell (`object::Cell`): refcounted, but neither an object nor a string, so no
    /// property path or conversion reads it as one. Only the cell opcodes and closure creation
    /// handle a cell; anything else that meets one reports an internal error (`error::cell_leak`).
    #[inline(always)]
    pub(crate) fn cell(p: *const Header) -> Value {
        debug_assert!(!p.is_null() && (p as u64) <= PTR_MASK);
        Value(TAG_CELL | p as u64)
    }

    /// A raw pointer parked in a register (the frame link). It reads as a double, so the
    /// reference-count checks leave it alone.
    #[inline(always)]
    pub(crate) fn raw_ptr<T>(p: *const T) -> Value {
        Value(p as u64)
    }

    #[inline(always)]
    pub fn is_int(self) -> bool {
        self.0 >= INT_BASE
    }

    #[inline(always)]
    pub fn both_int(a: Value, b: Value) -> bool {
        (a.0 & b.0) >= INT_BASE
    }

    #[inline(always)]
    pub fn as_int(self) -> i32 {
        self.0 as i32
    }

    #[inline(always)]
    pub fn is_double(self) -> bool {
        self.0 <= DEFAULT_NAN
    }

    #[inline(always)]
    pub fn as_double(self) -> f64 {
        f64::from_bits(self.0)
    }

    /// The numeric value of an int32 or a double.
    #[inline(always)]
    pub fn to_f64(self) -> Option<f64> {
        if self.is_double() {
            Some(f64::from_bits(self.0))
        } else if self.is_int() {
            Some(self.as_int() as f64)
        } else {
            None
        }
    }

    /// Refcounted (object, string, cell, BigInt).
    #[inline(always)]
    pub fn is_heap(self) -> bool {
        self.0.wrapping_sub(HEAP_FIRST) < HEAP_SPAN
    }

    #[inline(always)]
    pub fn is_object(self) -> bool {
        self.0.wrapping_sub(HEAP_FIRST) < OBJECT_SPAN
    }

    #[inline(always)]
    pub fn is_string(self) -> bool {
        self.0 >> 48 == TAG_STRING >> 48
    }

    #[inline(always)]
    pub fn is_bigint(self) -> bool {
        self.0 >> 48 == TAG_BIGINT >> 48
    }

    /// The symbol whose property key is `key` (`rt::new_symbol`).
    #[inline(always)]
    pub(crate) const fn symbol(key: u32) -> Value {
        Value(TAG_SYMBOL | key as u64)
    }

    #[inline(always)]
    pub fn is_symbol(self) -> bool {
        self.0 >> 48 == TAG_SYMBOL >> 48
    }

    /// A symbol's property key.
    #[inline(always)]
    pub(crate) fn symbol_key(self) -> u32 {
        self.0 as u32
    }

    #[inline(always)]
    pub fn is_cell(self) -> bool {
        self.0 >> 48 == TAG_CELL >> 48
    }

    #[inline(always)]
    pub(crate) fn ptr<T>(self) -> *mut T {
        (self.0 & PTR_MASK) as *mut T
    }

    pub fn is_undefined(self) -> bool {
        self == Value::UNDEFINED
    }
}

/// `Debug` of a value whose cell is alive: a string shows its contents (`Debug` of a `Value`
/// shows only its address, since a value may outlive its cell).
///
/// # Safety
///
/// A heap `v` points to a live cell.
pub(crate) unsafe fn debug_text(v: Value) -> String {
    if v.is_string() {
        format!("{:?}", unsafe { crate::string::to_utf8_lossy(v.ptr()) })
    } else if v.is_bigint() {
        format!("{}n", String::from_utf8_lossy(&unsafe { crate::bigint::text(v, 10) }))
    } else {
        format!("{v:?}")
    }
}

/// Numbers and primitives by value, a heap value by its tag and address: it never reads the cell.
impl core::fmt::Debug for Value {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        if self.is_int() {
            write!(f, "{}", self.as_int())
        } else if self.is_double() {
            write!(f, "{:?}", self.as_double())
        } else if *self == Value::UNDEFINED {
            write!(f, "undefined")
        } else if *self == Value::NULL {
            write!(f, "null")
        } else if *self == Value::TRUE {
            write!(f, "true")
        } else if *self == Value::FALSE {
            write!(f, "false")
        } else if *self == Value::EXCEPTION {
            write!(f, "<exception>")
        } else if self.is_symbol() {
            write!(f, "<symbol {}>", self.0 as u32 & 0x7fff_ffff)
        } else if self.is_string() {
            write!(f, "<string {:#x}>", self.0 & PTR_MASK)
        } else if self.is_bigint() {
            write!(f, "<bigint {:#x}>", self.0 & PTR_MASK)
        } else {
            write!(f, "<heap {:#x}>", self.0)
        }
    }
}

/// `f` truncated toward zero when it fits an i32; some value that differs from `f` when it does
/// not (NaN, out of range), which is all `literal` (and `elems::int_key`) needs. On x64 that is
/// one `cvttsd2si` (it gives i32::MIN there): Rust's saturating `as` adds a clamp and a NaN test
/// around it.
#[inline(always)]
pub(crate) fn trunc_i32(f: f64) -> i32 {
    #[cfg(target_arch = "x86_64")]
    {
        use core::arch::x86_64::{_mm_cvttsd_si32, _mm_set_sd};
        // SSE2 is part of x86_64.
        unsafe { _mm_cvttsd_si32(_mm_set_sd(f)) }
    }
    // arm64's conversion saturates in hardware: `as` is one instruction there.
    #[cfg(not(target_arch = "x86_64"))]
    {
        f as i32
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    /// A cell is counted like every heap value, and is neither of the kinds the property paths
    /// and the conversions dereference.
    #[test]
    fn cell_tag() {
        let p = 0x1000 as *const Header;
        let c = Value::cell(p);
        assert!(c.is_heap() && c.is_cell());
        assert!(!c.is_object() && !c.is_string() && !c.is_int() && !c.is_double());
        assert_eq!(c.ptr::<Header>() as usize, 0x1000);
        assert!(Value::object(p).is_object() && !Value::object(p).is_cell());
    }
}
