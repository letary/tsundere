//! Magnitudes: the absolute value of a BigInt as 64-bit limbs, least significant first, with no
//! zero limb at the top (zero is no limb at all), and the schoolbook algorithms on them. Pure
//! arithmetic on slices: no cell, no sign, no limit; `bigint.rs` puts the sign, the cells and the
//! size limit around it. Correctness over speed: each operation is the textbook one (Knuth's
//! algorithm D for division, square-and-multiply for powers, repeated division by the largest
//! power of the radix that fits a limb for text), quadratic where the textbook is.

use core::cmp::Ordering;

/// `v` without its zero limbs at the top.
pub(crate) fn trim(mut v: Vec<u64>) -> Vec<u64> {
    while v.last() == Some(&0) {
        v.pop();
    }
    v
}

/// The number of bits of `a` (0 for zero).
pub(crate) fn bits(a: &[u64]) -> u64 {
    match a.last() {
        None => 0,
        Some(&t) => 64 * (a.len() as u64 - 1) + 64 - t.leading_zeros() as u64,
    }
}

pub(crate) fn cmp(a: &[u64], b: &[u64]) -> Ordering {
    a.len().cmp(&b.len()).then_with(|| a.iter().rev().cmp(b.iter().rev()))
}

pub(crate) fn add(a: &[u64], b: &[u64]) -> Vec<u64> {
    let (a, b) = if a.len() >= b.len() { (a, b) } else { (b, a) };
    let mut r = Vec::with_capacity(a.len() + 1);
    let mut carry = false;
    for (i, &x) in a.iter().enumerate() {
        let (s, c1) = x.overflowing_add(b.get(i).copied().unwrap_or(0));
        let (s, c2) = s.overflowing_add(carry as u64);
        r.push(s);
        carry = c1 | c2;
    }
    if carry {
        r.push(1);
    }
    r
}

/// `a - b`, where `a >= b`.
pub(crate) fn sub(a: &[u64], b: &[u64]) -> Vec<u64> {
    let mut r = Vec::with_capacity(a.len());
    let mut borrow = false;
    for (i, &x) in a.iter().enumerate() {
        let (d, b1) = x.overflowing_sub(b.get(i).copied().unwrap_or(0));
        let (d, b2) = d.overflowing_sub(borrow as u64);
        r.push(d);
        borrow = b1 | b2;
    }
    debug_assert!(!borrow, "a magnitude subtracted from a smaller one");
    trim(r)
}

pub(crate) fn mul(a: &[u64], b: &[u64]) -> Vec<u64> {
    if a.is_empty() || b.is_empty() {
        return Vec::new();
    }
    let mut r = vec![0u64; a.len() + b.len()];
    for (i, &x) in a.iter().enumerate() {
        let mut carry = 0u64;
        for (j, &y) in b.iter().enumerate() {
            let t = x as u128 * y as u128 + r[i + j] as u128 + carry as u128;
            r[i + j] = t as u64;
            carry = (t >> 64) as u64;
        }
        r[i + b.len()] = carry;
    }
    trim(r)
}

/// `a = a * m + c`.
pub(crate) fn mul_add_small(a: &mut Vec<u64>, m: u64, c: u64) {
    let mut carry = c;
    for x in a.iter_mut() {
        let t = *x as u128 * m as u128 + carry as u128;
        *x = t as u64;
        carry = (t >> 64) as u64;
    }
    if carry != 0 {
        a.push(carry);
    }
}

/// `a = a / d`, the remainder returned (`d != 0`).
pub(crate) fn div_small(a: &mut Vec<u64>, d: u64) -> u64 {
    let mut rem = 0u64;
    for x in a.iter_mut().rev() {
        let t = (rem as u128) << 64 | *x as u128;
        *x = (t / d as u128) as u64;
        rem = (t % d as u128) as u64;
    }
    while a.last() == Some(&0) {
        a.pop();
    }
    rem
}

/// `a << s` for `s < 64`, one limb longer (the top one may be zero).
fn shl_limbs(a: &[u64], s: u32) -> Vec<u64> {
    let mut r = Vec::with_capacity(a.len() + 1);
    let mut carry = 0u64;
    for &x in a {
        r.push(if s == 0 { x } else { x << s | carry });
        carry = if s == 0 { 0 } else { x >> (64 - s) };
    }
    r.push(carry);
    r
}

/// `(a / b, a % b)`, `b` not zero: Knuth's algorithm D (TAOCP 4.3.1), as Hacker's Delight writes
/// it (`divmnu`), on 64-bit limbs with 128-bit intermediates.
pub(crate) fn divrem(a: &[u64], b: &[u64]) -> (Vec<u64>, Vec<u64>) {
    debug_assert!(!b.is_empty(), "a division by zero");
    if cmp(a, b) == Ordering::Less {
        return (Vec::new(), a.to_vec());
    }
    if b.len() == 1 {
        let mut q = a.to_vec();
        let r = div_small(&mut q, b[0]);
        return (q, if r == 0 { Vec::new() } else { vec![r] });
    }
    let n = b.len();
    let m = a.len() - n;
    // Normalised: the divisor's top bit set, the dividend shifted alike (one limb longer).
    let s = b[n - 1].leading_zeros();
    let v = shl_limbs(b, s);
    let mut u = shl_limbs(a, s);
    let (vt, vn) = (v[n - 1] as u128, v[n - 2] as u128);
    let mut q = vec![0u64; m + 1];
    for j in (0..=m).rev() {
        let num = (u[j + n] as u128) << 64 | u[j + n - 1] as u128;
        let mut qhat = num / vt;
        let mut rhat = num % vt;
        while qhat >> 64 != 0 || qhat * vn > (rhat << 64 | u[j + n - 2] as u128) {
            qhat -= 1;
            rhat += vt;
            if rhat >> 64 != 0 {
                break;
            }
        }
        // u[j..=j+n] -= qhat * v
        let mut borrow = 0i128;
        let mut carry = 0u128;
        for i in 0..n {
            let p = qhat * v[i] as u128 + carry;
            carry = p >> 64;
            let t = u[i + j] as i128 - (p as u64) as i128 - borrow;
            u[i + j] = t as u64;
            borrow = (t < 0) as i128;
        }
        let t = u[j + n] as i128 - carry as i128 - borrow;
        u[j + n] = t as u64;
        if t < 0 {
            // One too many: add the divisor back.
            qhat -= 1;
            let mut c = 0u128;
            for i in 0..n {
                let s = u[i + j] as u128 + v[i] as u128 + c;
                u[i + j] = s as u64;
                c = s >> 64;
            }
            u[j + n] = u[j + n].wrapping_add(c as u64);
        }
        q[j] = qhat as u64;
    }
    // The remainder is u[..n], shifted back.
    let mut r = vec![0u64; n];
    for i in 0..n {
        r[i] = if s == 0 { u[i] } else { u[i] >> s | u[i + 1] << (64 - s) };
    }
    (trim(q), trim(r))
}

/// `a << n` (bits).
pub(crate) fn shl(a: &[u64], n: u64) -> Vec<u64> {
    if a.is_empty() {
        return Vec::new();
    }
    let (w, s) = ((n / 64) as usize, (n % 64) as u32);
    let mut r = vec![0u64; w];
    r.extend(shl_limbs(a, s));
    trim(r)
}

/// `a >> n` (bits), and whether a bit that was 1 was shifted out.
pub(crate) fn shr(a: &[u64], n: u64) -> (Vec<u64>, bool) {
    if n / 64 >= a.len() as u64 {
        return (Vec::new(), !a.is_empty());
    }
    let (w, s) = ((n / 64) as usize, (n % 64) as u32);
    let lost = a[..w].iter().any(|&x| x != 0) || (s != 0 && a[w] << (64 - s) != 0);
    let r = (w..a.len()).map(|i| if s == 0 { a[i] } else { a[i] >> s | a.get(i + 1).map_or(0, |&x| x << (64 - s)) }).collect();
    (trim(r), lost)
}

/// The low `n` limbs of the two's complement form of a signed magnitude, the sign extended.
fn twos(neg: bool, a: &[u64], n: usize) -> Vec<u64> {
    let mut r: Vec<u64> = (0..n).map(|i| a.get(i).copied().unwrap_or(0)).collect();
    if neg {
        negate(&mut r);
    }
    r
}

/// `r = -r` in two's complement over its limbs.
fn negate(r: &mut [u64]) {
    let mut carry = true;
    for x in r.iter_mut() {
        let (s, c) = (!*x).overflowing_add(carry as u64);
        *x = s;
        carry = c;
    }
}

/// A two's complement number (its top bit the sign) as a sign and a magnitude.
fn untwos(mut r: Vec<u64>) -> (bool, Vec<u64>) {
    let neg = r.last().is_some_and(|t| t >> 63 == 1);
    if neg {
        negate(&mut r);
    }
    (neg, trim(r))
}

#[derive(Clone, Copy)]
pub(crate) enum Bit {
    And,
    Or,
    Xor,
}

/// `x & y`, `x | y`, `x ^ y` of two signed magnitudes, as JS defines them: on the infinite two's
/// complement forms. One limb past the longer operand holds the sign.
pub(crate) fn bitwise(op: Bit, xn: bool, x: &[u64], yn: bool, y: &[u64]) -> (bool, Vec<u64>) {
    let n = x.len().max(y.len()) + 1;
    let (a, b) = (twos(xn, x, n), twos(yn, y, n));
    let r = a
        .iter()
        .zip(&b)
        .map(|(p, q)| match op {
            Bit::And => p & q,
            Bit::Or => p | q,
            Bit::Xor => p ^ q,
        })
        .collect();
    untwos(r)
}

/// `x mod 2^bits` of a signed magnitude (`BigInt.asUintN`): the low `bits` bits of its two's
/// complement form. The caller keeps `bits` within what it can hold.
pub(crate) fn low_bits(neg: bool, a: &[u64], bits: u64) -> Vec<u64> {
    let n = bits.div_ceil(64) as usize;
    let mut r = twos(neg, a, n.max(a.len() + 1));
    r.truncate(n);
    if bits % 64 != 0
        && let Some(t) = r.last_mut()
    {
        *t &= (1u64 << (bits % 64)) - 1;
    }
    trim(r)
}

/// Whether bit `i` of `a` is set.
pub(crate) fn bit(a: &[u64], i: u64) -> bool {
    a.get((i / 64) as usize).is_some_and(|x| x >> (i % 64) & 1 == 1)
}

/// `a ** e` (the caller has bounded the result's size).
pub(crate) fn pow(a: &[u64], mut e: u64) -> Vec<u64> {
    let mut r = vec![1u64];
    let mut b = a.to_vec();
    loop {
        if e & 1 == 1 {
            r = mul(&r, &b);
        }
        e >>= 1;
        if e == 0 {
            return r;
        }
        b = mul(&b, &b);
    }
}

/// The largest power of `radix` a limb holds, and its exponent: the digits one division gives.
fn chunk(radix: u32) -> (u64, usize) {
    let (mut p, mut k) = (radix as u64, 1);
    while let Some(q) = p.checked_mul(radix as u64) {
        p = q;
        k += 1;
    }
    (p, k)
}

/// The digits of `a` in `radix` (2..=36), most significant first, as ASCII (`0-9a-z`): "0" for
/// zero.
pub(crate) fn to_text(a: &[u64], radix: u32) -> Vec<u8> {
    const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    if a.is_empty() {
        return b"0".to_vec();
    }
    let (p, k) = chunk(radix);
    let mut t = a.to_vec();
    let mut chunks = Vec::with_capacity(a.len() * 64 / k + 1);
    while !t.is_empty() {
        chunks.push(div_small(&mut t, p));
    }
    let mut out = Vec::with_capacity(chunks.len() * k);
    for (i, &c) in chunks.iter().rev().enumerate() {
        let mut d = [0u8; 64];
        let mut c = c;
        for slot in d[..k].iter_mut().rev() {
            *slot = DIGITS[(c % radix as u64) as usize];
            c /= radix as u64;
        }
        // The first chunk without its leading zeros, the rest padded to `k` digits.
        let from = if i == 0 { d[..k].iter().position(|&x| x != b'0').unwrap_or(k - 1) } else { 0 };
        out.extend_from_slice(&d[from..k]);
    }
    out
}

/// The magnitude whose digits in `radix` these are (each below `radix`), most significant first.
pub(crate) fn from_digits(digits: &[u8], radix: u32) -> Vec<u64> {
    let (p, k) = chunk(radix);
    let mut r = Vec::new();
    for part in digits.chunks(k) {
        let v = part.iter().fold(0u64, |v, &d| v * radix as u64 + d as u64);
        let m = if part.len() == k { p } else { (radix as u64).pow(part.len() as u32) };
        mul_add_small(&mut r, m, v);
    }
    trim(r)
}

/// The double nearest to `a` (ties to even), infinity past the largest.
pub(crate) fn to_f64(a: &[u64]) -> f64 {
    let n = bits(a);
    if n <= 64 {
        return a.first().copied().unwrap_or(0) as f64;
    }
    if n > 1024 {
        return f64::INFINITY;
    }
    // The top 64 bits, the lowest of them set when a bit below them is (it is then below the
    // rounding position, where it breaks a tie the right way); the conversion of a u64 rounds
    // to nearest even.
    let shift = n - 64;
    let (top, lost) = shr(a, shift);
    let x = top[0] | lost as u64;
    (x as f64) * f64::from_bits((1023 + shift) << 52)
}

/// The magnitude of an integral double (`|f|`, finite).
pub(crate) fn from_f64(f: f64) -> Vec<u64> {
    let f = f.abs();
    if f < 18446744073709551616.0 {
        return trim(vec![f as u64]);
    }
    let b = f.to_bits();
    let exp = ((b >> 52) & 0x7ff) as u64 - 1075;
    let mant = b & ((1 << 52) - 1) | 1 << 52;
    shl(&[mant], exp)
}

/// The order of the signed magnitude `(neg, a)` and the double `f` (not NaN), by their values.
pub(crate) fn cmp_f64(neg: bool, a: &[u64], f: f64) -> Ordering {
    let xs = if a.is_empty() { 0 } else if neg { -1 } else { 1 };
    let ys = if f == 0.0 { 0 } else if f < 0.0 { -1 } else { 1 };
    if xs != ys || xs == 0 {
        return xs.cmp(&ys);
    }
    if f.is_infinite() {
        return if f > 0.0 { Ordering::Less } else { Ordering::Greater };
    }
    let t = f.abs().trunc();
    let frac = f.abs() != t;
    let o = cmp(a, &from_f64(t)).then(if frac { Ordering::Less } else { Ordering::Equal });
    if neg { o.reverse() } else { o }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dec(a: &[u64]) -> String {
        String::from_utf8(to_text(a, 10)).unwrap()
    }

    fn num(s: &str) -> Vec<u64> {
        from_digits(&s.bytes().map(|c| c - b'0').collect::<Vec<_>>(), 10)
    }

    #[test]
    fn text_round_trip() {
        for s in ["0", "1", "18446744073709551615", "18446744073709551616", "340282366920938463463374607431768211456", "1000000000000000000000000000000000000001"] {
            assert_eq!(dec(&num(s)), s);
        }
        assert_eq!(String::from_utf8(to_text(&num("255"), 16)).unwrap(), "ff");
        assert_eq!(String::from_utf8(to_text(&num("18446744073709551616"), 2)).unwrap(), format!("1{}", "0".repeat(64)));
        assert_eq!(String::from_utf8(to_text(&num("35"), 36)).unwrap(), "z");
    }

    #[test]
    fn division() {
        let check = |a: &[u64], b: &[u64]| {
            let (q, r) = divrem(a, b);
            assert_eq!(add(&mul(&q, b), &r), a, "{a:?} / {b:?}");
            assert_eq!(cmp(&r, b), Ordering::Less);
        };
        let a = num("123456789012345678901234567890123456789012345678901234567890");
        let b = num("987654321098765432109876543210");
        check(&a, &b);
        // 2^192 / 3: 0x5555... with remainder 1.
        let (q, r) = divrem(&[0, 0, 0, 1], &[3]);
        assert_eq!((q, r), (vec![0x5555_5555_5555_5555; 3], vec![1]));
        // A divisor whose top limb is all ones, and one that needs the add-back.
        let b = vec![u64::MAX, u64::MAX];
        let a = mul(&b, &[3, 7]);
        assert_eq!(divrem(&add(&a, &[5]), &b), (vec![3, 7], vec![5]));
        check(&[0, 0, 0x8000_0000_0000_0000], &[1, 0x8000_0000_0000_0000]);
        check(&[u64::MAX, u64::MAX, u64::MAX, 1], &[u64::MAX, 1]);
        check(&[7, 0, 0, 0, 5], &[0, 0, 3]);
    }

    #[test]
    fn doubles() {
        assert_eq!(to_f64(&num("9007199254740993")), 9007199254740992.0);
        assert_eq!(to_f64(&num("9007199254740995")), 9007199254740996.0);
        // Past 64 bits, a tie broken by a bit below the top 64.
        let x = add(&shl(&[1], 100), &shl(&[1], 47));
        assert_eq!(to_f64(&x), 2f64.powi(100));
        let x = add(&x, &[1]);
        assert_eq!(to_f64(&x), 2f64.powi(100) + 2f64.powi(48));
        assert_eq!(from_f64(1e20), num("100000000000000000000"));
        assert_eq!(cmp_f64(false, &num("5"), 5.5), Ordering::Less);
        assert_eq!(cmp_f64(true, &num("5"), -5.5), Ordering::Greater);
        assert_eq!(cmp_f64(false, &[], -0.0), Ordering::Equal);
    }

    #[test]
    fn twos_complement() {
        // -1 & 255 = 255; -256 | 15 = -241; -6 ^ 3 = -7
        assert_eq!(bitwise(Bit::And, true, &[1], false, &[255]), (false, vec![255]));
        assert_eq!(bitwise(Bit::Or, true, &[256], false, &[15]), (true, vec![241]));
        assert_eq!(bitwise(Bit::Xor, true, &[6], false, &[3]), (true, vec![7]));
        assert_eq!(low_bits(true, &[1], 64), vec![u64::MAX]);
        assert_eq!(low_bits(true, &[1], 65), vec![u64::MAX, 1]);
        assert_eq!(low_bits(false, &[0x1ff], 8), vec![0xff]);
    }
}
