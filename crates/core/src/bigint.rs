//! BigInt: the value, its cell and its operations. The magnitudes' arithmetic is `mag.rs`.
//!
//! A BigInt is an immutable heap value, as a string is: a value tags it `0xFFFB` (so it is never an
//! "object" and never a number), and its cell holds the sign and the magnitude:
//!
//! ```text
//! Header   kind = KIND_BIGINT, a = 1 when negative, b | c << 8 = the number of limbs (0 for zero)
//! limbs    the magnitude: u64s, least significant first, none of them zero at the top
//! ```
//!
//! **Two forms, one cell.** A value of at most one limb (|x| < 2^64: every mask of up to 64 bits,
//! an id, a timestamp, either sign) is a 16-byte cell of the smallest size class, and an operation
//! whose operands are both of that form computes in 128-bit integers, which no such operation
//! overflows: a sum, a difference, a product of two magnitudes, the bitwise operators on the two's
//! complement forms, a shift by less than 64. Anything larger is a magnitude of any length,
//! computed by the schoolbook algorithms; a result is always made without zero limbs at the top,
//! so it is in the small form again as soon as it fits one limb. A cell holds no reference: the
//! collector never looks at it (`gc.rs`), and a large one is a block of its own that no list
//! names, as a long string is.
//!
//! **The limit** is `MAX_BITS` (2^20 bits, 315,653 decimal digits, 128 KB): an operation whose
//! result would be larger raises a RangeError ("Maximum BigInt size exceeded", V8's message),
//! before it computes when the size is known first (a shift, a power, a product).
//!
//! The operators' meaning around this module (ToNumeric, mixing with numbers, the comparisons
//! with numbers and strings) is `interp/coerce.rs`'s; ToString and StringToBigInt are here, called
//! from `string::convert`.

mod mag;

use crate::object::{Header, KIND_BIGINT};
use crate::rt;
use crate::string::Units;
use crate::value::Value;
use crate::vm::Vm;
use core::cmp::Ordering;

pub(crate) use mag::Bit;

/// The most bits a BigInt has.
pub const MAX_BITS: u64 = 1 << 20;
const MAX_LIMBS: usize = (MAX_BITS / 64) as usize;
const _: () = assert!(MAX_LIMBS < 1 << 16, "the limbs' count is two bytes of the header");

const HEAD: usize = size_of::<Header>();

// ---------------------------------------------------------------------------------------------
// The cell

#[inline(always)]
unsafe fn len(h: *const Header) -> usize {
    unsafe { (*h).b as usize | ((*h).c as usize) << 8 }
}

#[inline(always)]
fn cell_size(n: usize) -> usize {
    HEAD + 8 * n
}

/// The sign and the magnitude of the BigInt `v`, borrowed for as long as the caller keeps it.
///
/// # Safety
///
/// `v` is a live BigInt.
#[inline(always)]
pub(crate) unsafe fn parts<'a>(v: Value) -> (bool, &'a [u64]) {
    unsafe {
        let h = v.ptr::<Header>();
        ((*h).a != 0, core::slice::from_raw_parts((h as *const u8).add(HEAD) as *const u64, len(h)))
    }
}

/// A new BigInt (owned) of this sign and magnitude (trimmed, at most `MAX_LIMBS`).
pub(crate) fn make(neg: bool, m: &[u64]) -> Value {
    let n = m.len();
    debug_assert!(n <= MAX_LIMBS && m.last() != Some(&0));
    unsafe {
        let h = rt::alloc_string(cell_size(n)) as *mut Header;
        h.write(Header { rc: 1, kind: KIND_BIGINT, a: (neg && n > 0) as u8, b: n as u8, c: (n >> 8) as u8 });
        core::ptr::copy_nonoverlapping(m.as_ptr(), (h as *mut u8).add(HEAD) as *mut u64, n);
        Value::bigint(h)
    }
}

/// Called by `free_object` when the count reaches zero.
pub(crate) unsafe fn free(h: *mut Header) {
    unsafe { rt::free_string(h as *mut u8, cell_size(len(h))) }
}

// ---------------------------------------------------------------------------------------------
// The small form

/// The value of a BigInt of at most one limb.
#[inline(always)]
unsafe fn small(v: Value) -> Option<i128> {
    unsafe {
        let h = v.ptr::<Header>();
        match len(h) {
            0 => Some(0),
            1 => {
                let m = *((h as *const u8).add(HEAD) as *const u64) as i128;
                Some(if (*h).a != 0 { -m } else { m })
            }
            _ => None,
        }
    }
}

/// The BigInt of a magnitude below 2^128 and a sign.
#[inline]
fn of_u128(neg: bool, m: u128) -> Value {
    let (lo, hi) = (m as u64, (m >> 64) as u64);
    if hi != 0 {
        make(neg, &[lo, hi])
    } else if lo != 0 {
        make(neg, &[lo])
    } else {
        make(false, &[])
    }
}

#[inline]
fn of_i128(r: i128) -> Value {
    of_u128(r < 0, r.unsigned_abs())
}

/// A BigInt of an `i64` (owned).
pub(crate) fn of_i64(i: i64) -> Value {
    of_i128(i as i128)
}

/// The BigInt of a 64-bit word (owned): its two's complement `i64` (`signed`) or its `u64`. A
/// `BigInt64Array`'s or a `BigUint64Array`'s element as a read gives it, and DataView's
/// `getBigInt64` / `getBigUint64`: the small form written at once (a cell of the smallest size
/// class, or the header alone for 0n), with no slice and no 128-bit value. Out of line: the typed
/// arrays' element reads inline their other types around it.
#[inline(never)]
pub(crate) fn of_word(w: u64, signed: bool) -> Value {
    let neg = signed && (w as i64) < 0;
    let m = if neg { w.wrapping_neg() } else { w };
    let n = (m != 0) as usize;
    unsafe {
        let h = rt::alloc(cell_size(n)) as *mut Header;
        h.write(Header { rc: 1, kind: KIND_BIGINT, a: neg as u8, b: n as u8, c: 0 });
        if n != 0 {
            *((h as *mut u8).add(HEAD) as *mut u64) = m;
        }
        Value::bigint(h)
    }
}

/// The low 64 bits of the BigInt's two's complement form: what ToBigInt64 and ToBigUint64 keep (a
/// typed array's element, DataView's `setBigInt64` / `setBigUint64`), for a value of any size: the
/// magnitude's low limb, negated for a negative value (-x modulo 2^64 is -(x modulo 2^64)).
///
/// # Safety
///
/// `x` is a live BigInt.
#[inline]
pub(crate) unsafe fn low_word(x: Value) -> u64 {
    unsafe {
        let h = x.ptr::<Header>();
        let m = if len(h) == 0 { 0 } else { *((h as *const u8).add(HEAD) as *const u64) };
        if (*h).a != 0 { m.wrapping_neg() } else { m }
    }
}

// ---------------------------------------------------------------------------------------------
// The operators. Each takes BigInts (borrowed) and returns the result (owned), or `EXCEPTION`
// with the RangeError raised.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Pow,
    And,
    Or,
    Xor,
    Shl,
    Shr,
}

fn too_big(vm: *mut Vm) -> Value {
    unsafe { (*vm).throw_range_error("Maximum BigInt size exceeded") }
}

/// The BigInt of a magnitude computed, or the RangeError of one past the limit.
fn result(vm: *mut Vm, neg: bool, m: Vec<u64>) -> Value {
    if m.len() > MAX_LIMBS { too_big(vm) } else { make(neg, &m) }
}

/// `x op y` of two BigInts.
///
/// # Safety
///
/// `x` and `y` are live BigInts.
pub(crate) unsafe fn binary(vm: *mut Vm, op: Op, x: Value, y: Value) -> Value {
    unsafe {
        if let (Some(a), Some(b)) = (small(x), small(y)) {
            match op {
                Op::Add => return of_i128(a + b),
                Op::Sub => return of_i128(a - b),
                Op::Mul => return of_u128((a < 0) != (b < 0), a.unsigned_abs() * b.unsigned_abs()),
                Op::Div | Op::Rem if b == 0 => return (*vm).throw_range_error("Division by zero"),
                // Truncated toward zero, the remainder with the dividend's sign: as JS's.
                Op::Div => return of_i128(a / b),
                Op::Rem => return of_i128(a % b),
                Op::And => return of_i128(a & b),
                Op::Or => return of_i128(a | b),
                Op::Xor => return of_i128(a ^ b),
                Op::Shl | Op::Shr => {
                    let k = if op == Op::Shl { b } else { -b };
                    if (0..64).contains(&k) {
                        return of_u128(a < 0, a.unsigned_abs() << k);
                    }
                    if k < 0 {
                        // Floor division by 2^-k: the arithmetic shift.
                        return of_i128(a >> (-k).min(127));
                    }
                }
                Op::Pow if (0..128).contains(&b) => {
                    if let Some(p) = a.unsigned_abs().checked_pow(b as u32) {
                        return of_u128(a < 0 && b & 1 == 1, p);
                    }
                }
                Op::Pow => {}
            }
        }
        // A quotient or a remainder of magnitudes below 2^128 (a product reduced modulo a
        // 64-bit number, `x * k % m`): in 128 bits too, no buffer.
        if matches!(op, Op::Div | Op::Rem) {
            let ((xn, a), (yn, b)) = (parts(x), parts(y));
            if a.len() <= 2 && (1..=2).contains(&b.len()) {
                let wide = |m: &[u64]| m.iter().rev().fold(0u128, |v, &l| v << 64 | l as u128);
                let (p, q) = (wide(a), wide(b));
                return if op == Op::Div { of_u128(xn != yn, p / q) } else { of_u128(xn, p % q) };
            }
        }
        big(vm, op, x, y)
    }
}

/// `binary` on the magnitudes, for operands or results past the small form.
#[cold]
#[inline(never)]
unsafe fn big(vm: *mut Vm, op: Op, x: Value, y: Value) -> Value {
    unsafe {
        let ((xn, a), (yn, b)) = (parts(x), parts(y));
        match op {
            Op::Add | Op::Sub => {
                let yn = yn != (op == Op::Sub);
                if xn == yn {
                    return result(vm, xn, mag::add(a, b));
                }
                match mag::cmp(a, b) {
                    Ordering::Less => result(vm, yn, mag::sub(b, a)),
                    _ => result(vm, xn, mag::sub(a, b)),
                }
            }
            Op::Mul => {
                if !a.is_empty() && !b.is_empty() && mag::bits(a) + mag::bits(b) - 1 > MAX_BITS {
                    return too_big(vm);
                }
                result(vm, xn != yn, mag::mul(a, b))
            }
            Op::Div | Op::Rem => {
                if b.is_empty() {
                    return (*vm).throw_range_error("Division by zero");
                }
                let (q, r) = mag::divrem(a, b);
                if op == Op::Div { make(xn != yn, &q) } else { make(xn, &r) }
            }
            Op::Pow => {
                if yn {
                    return (*vm).throw_range_error("Exponent must be non-negative");
                }
                if b.is_empty() {
                    return make(false, &[1]);
                }
                if a.is_empty() || a == [1] {
                    return make(xn && b[0] & 1 == 1, a);
                }
                // |x| >= 2: the result has at least (bits(x) - 1) * y + 1 bits.
                if b.len() > 1 || (mag::bits(a) - 1).saturating_mul(b[0]) >= MAX_BITS {
                    return too_big(vm);
                }
                result(vm, xn && b[0] & 1 == 1, mag::pow(a, b[0]))
            }
            Op::And | Op::Or | Op::Xor => {
                let bit = match op {
                    Op::And => Bit::And,
                    Op::Or => Bit::Or,
                    _ => Bit::Xor,
                };
                let (n, m) = mag::bitwise(bit, xn, a, yn, b);
                make(n, &m)
            }
            Op::Shl | Op::Shr => {
                // A count of more than one limb is past any limit: as u64::MAX.
                let k = if b.len() > 1 { u64::MAX } else { b.first().copied().unwrap_or(0) };
                if (op == Op::Shl) != yn {
                    if a.is_empty() {
                        return make(false, &[]);
                    }
                    if k > MAX_BITS {
                        return too_big(vm);
                    }
                    result(vm, xn, mag::shl(a, k))
                } else {
                    // Floor: a negative value that loses a set bit is one further from zero.
                    let (q, lost) = mag::shr(a, k);
                    let q = if xn && lost { mag::add(&q, &[1]) } else { q };
                    make(xn, &q)
                }
            }
        }
    }
}

/// `-x` (owned).
///
/// # Safety
///
/// `x` is a live BigInt.
pub(crate) unsafe fn neg(x: Value) -> Value {
    unsafe {
        let (n, m) = parts(x);
        make(!n, m)
    }
}

/// `~x`, which is `-x - 1` (owned).
///
/// # Safety
///
/// `x` is a live BigInt.
pub(crate) unsafe fn not(x: Value) -> Value {
    unsafe {
        if let Some(a) = small(x) {
            return of_i128(!a);
        }
        let (n, m) = parts(x);
        // ~x of a negative x is |x| - 1; of a non-negative one -(x + 1). Neither passes the limit
        // by more than the limb `add` may grow, which only a value of all ones can need.
        if n { make(false, &mag::sub(m, &[1])) } else { make(true, &mag::add(m, &[1])) }
    }
}

/// `x + d` for a small `d` (`++` and `--`), owned; `EXCEPTION` past the limit.
///
/// # Safety
///
/// `x` is a live BigInt.
pub(crate) unsafe fn add_small(vm: *mut Vm, x: Value, d: i64) -> Value {
    unsafe {
        if let Some(a) = small(x) {
            return of_i128(a + d as i128);
        }
        let y = of_i64(d);
        let r = big(vm, Op::Add, x, y);
        crate::object::decref(y);
        r
    }
}

// ---------------------------------------------------------------------------------------------
// Comparisons, equality, hashing

/// The order of two BigInts.
///
/// # Safety
///
/// `x` and `y` are live BigInts.
pub(crate) unsafe fn compare(x: Value, y: Value) -> Ordering {
    unsafe {
        let ((xn, a), (yn, b)) = (parts(x), parts(y));
        match (xn, yn) {
            (false, true) => Ordering::Greater,
            (true, false) => Ordering::Less,
            (false, false) => mag::cmp(a, b),
            (true, true) => mag::cmp(b, a),
        }
    }
}

/// Whether two BigInts have the same value (`===`, SameValue): their headers but the counts (the
/// kind, the sign, the length), then their limbs. No call: `strict_eq_slow` keeps no frame for it.
///
/// # Safety
///
/// `x` and `y` are live BigInts.
#[inline(always)]
pub(crate) unsafe fn equals(x: Value, y: Value) -> bool {
    unsafe {
        let (a, b) = (x.ptr::<u64>() as *const u64, y.ptr::<u64>() as *const u64);
        if (*a ^ *b) >> 32 != 0 {
            return false;
        }
        let n = len(a as *const Header);
        let mut i = 1;
        while i <= n {
            if *a.add(i) != *b.add(i) {
                return false;
            }
            i += 1;
        }
        true
    }
}

/// The order of a BigInt and a number, by their mathematical values; `None` for NaN.
///
/// # Safety
///
/// `x` is a live BigInt.
pub(crate) unsafe fn compare_f64(x: Value, f: f64) -> Option<Ordering> {
    unsafe {
        if f.is_nan() {
            return None;
        }
        if let Some(a) = small(x)
            && f.abs() < 9007199254740992.0
            && f.fract() == 0.0
        {
            return Some(a.cmp(&(f as i128)));
        }
        let (n, m) = parts(x);
        Some(mag::cmp_f64(n, m, f))
    }
}

/// A hash of the value: equal BigInts hash alike (`Map` and `Set` keys).
///
/// # Safety
///
/// `x` is a live BigInt.
pub(crate) unsafe fn hash(x: Value) -> u64 {
    unsafe {
        let (n, m) = parts(x);
        m.iter().fold(n as u64 ^ 0xB16_B16, |h, &l| (h ^ l).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(29))
    }
}

/// Whether the BigInt is 0n (ToBoolean).
///
/// # Safety
///
/// `x` is a live BigInt.
#[inline]
pub(crate) unsafe fn is_zero(x: Value) -> bool {
    unsafe { len(x.ptr()) == 0 }
}

// ---------------------------------------------------------------------------------------------
// Numbers

/// The number nearest to the BigInt (`Number(x)`): ties to even, an infinity past the largest.
///
/// # Safety
///
/// `x` is a live BigInt.
pub(crate) unsafe fn to_f64(x: Value) -> f64 {
    unsafe {
        let (n, m) = parts(x);
        let f = mag::to_f64(m);
        if n { -f } else { f }
    }
}

/// The array index the BigInt names as a key (its text is a canonical index): 0 ..= 2^32 - 2.
///
/// # Safety
///
/// `x` is a live BigInt.
pub(crate) unsafe fn array_index(x: Value) -> Option<u32> {
    unsafe {
        match parts(x) {
            (false, []) => Some(0),
            (false, [m]) if *m < u32::MAX as u64 => Some(*m as u32),
            _ => None,
        }
    }
}

/// The value as an `i64`, when it fits one.
///
/// # Safety
///
/// `x` is a live BigInt.
pub(crate) unsafe fn to_i64(x: Value) -> Option<i64> {
    unsafe { small(x).and_then(|a| i64::try_from(a).ok()) }
}

/// NumberToBigInt: the BigInt of an integral number (owned); `None` for a fraction, NaN or an
/// infinity (JS's RangeError, raised by the caller).
pub(crate) fn of_f64(f: f64) -> Option<Value> {
    if !f.is_finite() || f.fract() != 0.0 {
        return None;
    }
    if f.abs() < 18446744073709551616.0 {
        return Some(of_u128(f < 0.0, f.abs() as u64 as u128));
    }
    Some(make(f < 0.0, &mag::from_f64(f)))
}

// ---------------------------------------------------------------------------------------------
// Text

/// The text of the BigInt in `radix` (2..=36): its digits, `-` before them when it is negative.
///
/// # Safety
///
/// `x` is a live BigInt.
pub(crate) unsafe fn text(x: Value, radix: u32) -> Vec<u8> {
    unsafe { with_text(x, radix, |t| t.to_vec()) }
}

/// `f` of the BigInt's text in `radix` (as `text`): a value of one limb is written on the stack (in
/// radix 10 by a constant divisor, in a power of two by shifts), a larger one into a buffer.
///
/// # Safety
///
/// `x` is a live BigInt.
pub(crate) unsafe fn with_text<R>(x: Value, radix: u32, f: impl FnOnce(&[u8]) -> R) -> R {
    const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    unsafe {
        let (n, m) = parts(x);
        if m.len() <= 1 {
            let mut buf = [0u8; 65];
            let mut at = buf.len();
            let mut v = m.first().copied().unwrap_or(0);
            let mut put = |d: u64| {
                at -= 1;
                buf[at] = DIGITS[d as usize];
            };
            if radix == 10 {
                loop {
                    put(v % 10);
                    v /= 10;
                    if v == 0 {
                        break;
                    }
                }
            } else if radix.is_power_of_two() {
                let (s, mask) = (radix.trailing_zeros(), radix as u64 - 1);
                loop {
                    put(v & mask);
                    v >>= s;
                    if v == 0 {
                        break;
                    }
                }
            } else {
                loop {
                    put(v % radix as u64);
                    v /= radix as u64;
                    if v == 0 {
                        break;
                    }
                }
            }
            if n {
                at -= 1;
                buf[at] = b'-';
            }
            return f(&buf[at..]);
        }
        let mut t = mag::to_text(m, radix);
        if n {
            t.insert(0, b'-');
        }
        f(&t)
    }
}

/// StringToBigInt: the BigInt a string's text is (owned), `None` when it is none. The text is
/// StringIntegerLiteral: white space around; empty is 0n; a decimal with an optional sign, or
/// `0x` / `0o` / `0b` and digits with none; no separators, no fraction, no exponent, no `n`.
pub(crate) fn parse(u: Units) -> Option<Value> {
    let is_space = crate::string::convert::is_space;
    let mut from = 0;
    let mut to = u.len();
    while from < to && is_space(u.at(from)) {
        from += 1;
    }
    while to > from && is_space(u.at(to - 1)) {
        to -= 1;
    }
    if from == to {
        return Some(make(false, &[]));
    }
    let at = |i: usize| u.at(i);
    let (mut neg, mut radix) = (false, 10);
    if to - from > 2 && at(from) == b'0' as u16 {
        radix = match at(from + 1) | 0x20 {
            0x78 => 16,
            0x6f => 8,
            0x62 => 2,
            _ => 10,
        };
        if radix != 10 {
            from += 2;
        }
    }
    if radix == 10 && (at(from) == b'+' as u16 || at(from) == b'-' as u16) {
        neg = at(from) == b'-' as u16;
        from += 1;
    }
    if from == to {
        return None;
    }
    let mut digits = Vec::with_capacity(to - from);
    for i in from..to {
        let c = at(i);
        let d = match c {
            0x30..=0x39 => c - 0x30,
            0x61..=0x7a => c - 0x61 + 10,
            0x41..=0x5a => c - 0x41 + 10,
            _ => return None,
        };
        if d as u32 >= radix {
            return None;
        }
        digits.push(d as u8);
    }
    let m = mag::from_digits(&digits, radix);
    // A literal past the limit is no BigInt this engine has: as a text that is none.
    if m.len() > MAX_LIMBS {
        return None;
    }
    Some(make(neg, &m))
}

// ---------------------------------------------------------------------------------------------
// BigInt.asIntN / asUintN

/// `BigInt.asUintN(bits, x)` (`signed`: `asIntN`), owned; `EXCEPTION` with the RangeError of a
/// result past the limit.
///
/// # Safety
///
/// `x` is a live BigInt.
pub(crate) unsafe fn as_n(vm: *mut Vm, bits: u64, x: Value, signed: bool) -> Value {
    unsafe {
        let (n, m) = parts(x);
        let size = mag::bits(m);
        if signed {
            if bits == 0 {
                return make(false, &[]);
            }
            // |x| < 2^(bits - 1): x itself.
            if size < bits {
                return make(n, m);
            }
            // Here bits <= size <= MAX_BITS.
            let u = mag::low_bits(n, m, bits);
            if mag::bit(&u, bits - 1) {
                return make(true, &mag::sub(&mag::shl(&[1], bits), &u));
            }
            return make(false, &u);
        }
        if !n && size <= bits {
            return make(false, m);
        }
        // A negative value's residue has `bits` bits.
        if bits > MAX_BITS {
            return too_big(vm);
        }
        result(vm, false, mag::low_bits(n, m, bits))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::decref;

    fn text_of(v: Value) -> String {
        let s = String::from_utf8(unsafe { text(v, 10) }).unwrap();
        unsafe { decref(v) };
        s
    }

    fn big(s: &str) -> Value {
        let u: Vec<u16> = s.encode_utf16().collect();
        parse(Units::Wide(&u)).unwrap()
    }

    fn op(o: Op, x: &str, y: &str) -> String {
        let (a, b) = (big(x), big(y));
        let r = unsafe { binary(core::ptr::null_mut(), o, a, b) };
        unsafe {
            decref(a);
            decref(b);
        }
        text_of(r)
    }

    #[test]
    fn small_and_big() {
        let _rt = rt::lock();
        assert_eq!(op(Op::Add, "18446744073709551615", "1"), "18446744073709551616");
        assert_eq!(op(Op::Sub, "-18446744073709551615", "1"), "-18446744073709551616");
        assert_eq!(op(Op::Mul, "18446744073709551615", "-18446744073709551615"), "-340282366920938463426481119284349108225");
        assert_eq!(op(Op::Div, "-7", "2"), "-3");
        assert_eq!(op(Op::Rem, "-7", "2"), "-1");
        assert_eq!(op(Op::Shl, "1", "64"), "18446744073709551616");
        assert_eq!(op(Op::Shr, "-1", "1000"), "-1");
        assert_eq!(op(Op::Shr, "-18446744073709551617", "1"), "-9223372036854775809");
        assert_eq!(op(Op::And, "-1", "18446744073709551615"), "18446744073709551615");
        assert_eq!(op(Op::Pow, "-3", "41"), "-36472996377170786403");
        assert_eq!(op(Op::Pow, "2", "200"), "1606938044258990275541962092341162602522202993782792835301376");
        assert_eq!(text_of(big("  0x10  ")), "16");
        assert!(parse(Units::Narrow(b"-0x10")).is_none());
        assert!(parse(Units::Narrow(b"1n")).is_none());
        assert_eq!(text_of(parse(Units::Narrow(b"")).unwrap()), "0");
    }
}
